//! The animation background in the app: GPU textures for paper textures (one small
//! repeating tile each) and pictures (decoded off the UI thread, at most 2048 px).
//!
//! Like `Thumbs`, methods take `&self` so drawing code holding `&Editor` can use them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Color32, CornerRadius, Pos2, Rect, TextureOptions, TextureWrapMode};
use halos_core::backdrop::{self, Background, Backdrop, PaperTexture, Picture};
use halos_core::{Id, Project};

/// Longest side a background picture is decoded to.
const PICTURE_MAX: u32 = 2048;
/// Pictures kept decoded (a 2048 px one is 16 MB).
const MAX_PICTURES: usize = 4;

enum Pic {
    Pending,
    Ready { picture: Picture, tex: Option<egui::TextureHandle> },
    /// Unreadable, or not a picture: plain paper.
    None,
}

type DoneRx = Receiver<(Id, Option<Picture>)>;

#[derive(Default)]
pub struct Backdrops {
    tiles: RefCell<HashMap<PaperTexture, egui::TextureHandle>>,
    checks: RefCell<Option<egui::TextureHandle>>,
    pictures: RefCell<HashMap<Id, Pic>>,
    jobs: RefCell<Option<Sender<(Id, String)>>>,
    done: RefCell<Option<DoneRx>>,
    ctx: RefCell<Option<egui::Context>>,
}

impl Backdrops {
    /// Call once per frame before drawing: takes finished pictures.
    pub fn begin_frame(&self, ctx: &egui::Context) {
        if self.ctx.borrow().is_none() {
            *self.ctx.borrow_mut() = Some(ctx.clone());
        }
        let done = self.done.borrow();
        let Some(rx) = done.as_ref() else { return };
        let mut pics = self.pictures.borrow_mut();
        for (id, p) in rx.try_iter() {
            pics.insert(id, p.map_or(Pic::None, |picture| Pic::Ready { picture, tex: None }));
        }
    }

    /// The picture of a picture background, starting to read it if needed; `None` until
    /// it's ready (or when it can't be read).
    fn picture(&self, project: &Project, id: Id) -> Option<Picture> {
        let mut pics = self.pictures.borrow_mut();
        match pics.get(&id) {
            Some(Pic::Ready { picture, .. }) => return Some(picture.clone()),
            Some(_) => return None,
            None => {}
        }
        let path = project.media(id)?.path.clone();
        if pics.len() >= MAX_PICTURES {
            // Forget the ones not shown now; they are read again if they come back.
            pics.retain(|k, _| *k == id);
        }
        pics.insert(id, Pic::Pending);
        self.send(id, path);
        None
    }

    fn send(&self, id: Id, path: String) {
        let mut jobs = self.jobs.borrow_mut();
        if jobs.is_none() {
            let (tx, rx) = channel::<(Id, String)>();
            let (done_tx, done_rx) = channel();
            let ctx = self.ctx.borrow().clone();
            std::thread::Builder::new()
                .name("halos-backdrop".into())
                .spawn(move || {
                    for (id, path) in rx {
                        if done_tx.send((id, load(&path))).is_err() {
                            return;
                        }
                        if let Some(c) = &ctx {
                            c.request_repaint();
                        }
                    }
                })
                .ok();
            *jobs = Some(tx);
            *self.done.borrow_mut() = Some(done_rx);
        }
        if let Some(tx) = jobs.as_ref() {
            let _ = tx.send((id, path));
        }
    }

    /// `true` once any picture background has finished decoding (or failed / isn't a picture).
    pub fn settled(&self, project: &Project, bg: &Background) -> bool {
        let Background::Picture(id) = bg else { return true };
        if self.picture(project, *id).is_some() {
            return true;
        }
        !matches!(self.pictures.borrow().get(id), Some(Pic::Pending))
    }

    /// `bg` ready to render frames on (thumbnails), and a key that changes when what it
    /// looks like does (a picture finishing loading included).
    pub fn backdrop(&self, project: &Project, bg: &Background) -> (Backdrop, u64) {
        use std::hash::{Hash, Hasher};
        let picture = match bg {
            Background::Picture(id) => self.picture(project, *id),
            _ => None,
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{bg:?}").hash(&mut h);
        picture.is_some().hash(&mut h);
        (Backdrop::new(bg, picture), h.finish())
    }

    /// Paints `bg` on the page with these corners (clockwise from its top left; it may be
    /// turned), which shows a `size` (`[w, h]`) canvas.
    pub fn paint(&self, ctx: &egui::Context, p: &egui::Painter, project: &Project, page: [Pos2; 4], bg: &Background, size: [u32; 2]) {
        let [w, h] = size;
        let upright = page[0].y == page[1].y && page[0].x < page[1].x && page[0].x == page[3].x && page[0].y < page[3].y;
        let paper = |c: [u8; 3]| {
            let c = Color32::from_rgb(c[0], c[1], c[2]);
            if upright {
                p.rect_filled(Rect::from_min_max(page[0], page[2]), CornerRadius::same(2), c);
            } else {
                p.add(egui::Shape::convex_polygon(page.to_vec(), c, egui::Stroke::NONE));
            }
        };
        let picture_on = |tex: egui::TextureId, uv: Rect| {
            if upright {
                p.image(tex, Rect::from_min_max(page[0], page[2]), uv, Color32::WHITE);
            } else {
                crate::panels::anim_paint::textured_quad(p, tex, page, uv, Color32::WHITE);
            }
        };
        match bg {
            Background::Color(c) => {
                paper(*c);
            }
            Background::Texture(t) => {
                let tex = self.tile(ctx, *t);
                // The tile repeats: one tile per TILE canvas pixels.
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(w as f32 / backdrop::TILE as f32, h as f32 / backdrop::TILE as f32));
                picture_on(tex.id(), uv);
            }
            Background::Clear => {
                let tex = self.checks(ctx);
                // Two squares a side, repeated.
                let k = 2.0 * backdrop::check_size(w, h) as f32;
                picture_on(tex.id(), Rect::from_min_max(Pos2::ZERO, Pos2::new(w as f32 / k, h as f32 / k)));
            }
            Background::Picture(id) => {
                paper(backdrop::PAPER);
                if self.picture(project, *id).is_none() {
                    return;
                }
                let mut pics = self.pictures.borrow_mut();
                let Some(Pic::Ready { picture, tex }) = pics.get_mut(id) else { return };
                let tex = tex.get_or_insert_with(|| {
                    let img = egui::ColorImage::from_rgba_unmultiplied([picture.width as usize, picture.height as usize], &picture.rgba);
                    ctx.load_texture("anim_background", img, TextureOptions::LINEAR)
                });
                let (a, b) = backdrop::cover_uv(picture.width, picture.height, w, h);
                picture_on(tex.id(), Rect::from_min_max(Pos2::new(a[0], a[1]), Pos2::new(b[0], b[1])));
            }
        }
    }

    /// The checkerboard behind see-through pictures, made once.
    pub fn checks(&self, ctx: &egui::Context) -> egui::TextureHandle {
        self.checks
            .borrow_mut()
            .get_or_insert_with(|| {
                let [a, b] = backdrop::CHECKS.map(|c| Color32::from_rgb(c[0], c[1], c[2]));
                ctx.load_texture("paper_checks", egui::ColorImage::new([2, 2], vec![a, b, b, a]), TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::NEAREST })
            })
            .clone()
    }

    /// A paper texture's repeating tile on the GPU, made once.
    pub fn tile(&self, ctx: &egui::Context, t: PaperTexture) -> egui::TextureHandle {
        self.tiles
            .borrow_mut()
            .entry(t)
            .or_insert_with(|| {
                let px = backdrop::texture_tile(t);
                let rgba: Vec<u8> = px.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect();
                let n = backdrop::TILE as usize;
                let img = egui::ColorImage::from_rgba_unmultiplied([n, n], &rgba);
                ctx.load_texture(format!("paper_{}", t.name()), img, TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::LINEAR })
            })
            .clone()
    }
}

/// Reads a picture for a background, at most [`PICTURE_MAX`] px on its longest side.
pub fn load(path: &str) -> Option<Picture> {
    let (f, _, _) = halos_media::decode::image_thumbnail(path, PICTURE_MAX, PICTURE_MAX)?;
    Some(Picture { width: f.width, height: f.height, rgba: std::sync::Arc::new(f.data) })
}
