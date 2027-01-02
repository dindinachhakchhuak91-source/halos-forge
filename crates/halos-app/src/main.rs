#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod app;
mod autosave;
mod compositor;
mod connect;
mod encore;
mod editing;
mod export;
mod gpu;
mod keymap;
mod new_project;
mod panels;
mod preview;
use halos_agent::project_file;
mod theme;
mod backdrops;
mod thumbs;
mod waves;
mod timeline;

fn main() -> eframe::Result {
    // Started by another Halos to look at one plug-in, in case it crashes.
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == halos_audio::plugins::CHECK) {
        if let Some(f) = args.next() {
            halos_audio::plugins::answer(std::path::Path::new(&f));
        }
        return Ok(());
    }
    // Or to make one normal map for Advance Lighting, which a graphics driver may not survive.
    let mut args = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned());
    let what = args.next();
    // Or to follow an outline through a clip, for the Rotoscope.
    if what.as_deref() == Some(halos_roto::FOLLOW) {
        halos_roto::answer(&args.next().unwrap_or_default());
        return Ok(());
    }
    // Or to give recordings another voice, for the Advance Voice Changer.
    if what.as_deref() == Some(halos_voice::CHANGE) {
        halos_voice::answer(&args.next().unwrap_or_default());
        return Ok(());
    }
    if what.is_some_and(|a| a == halos_normals::MAKE) {
        if let Some(job) = args.next() {
            halos_normals::answer(&job);
        }
        return Ok(());
    }
    let mut wgpu_options = eframe::NativeOptions::default().wgpu_options;
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        // Draw on the GPU the screen is plugged into (see gpu.rs).
        setup.native_adapter_selector = Some(std::sync::Arc::new(gpu::pick_adapter));
        // On Windows, only load DirectX 12: listing Vulkan and OpenGL adapters too loads
        // every vendor's drivers for those (memory), including old Intel Vulkan drivers
        // that crash. `WGPU_BACKEND=vulkan` etc. still overrides.
        if cfg!(windows) && eframe::wgpu::Backends::from_env().is_none() {
            setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        }
        // Graphics memory is reserved in small blocks as it's needed, not in big ones ahead.
        let describe = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| eframe::wgpu::DeviceDescriptor { memory_hints: eframe::wgpu::MemoryHints::MemoryUsage, ..describe(adapter) });
    }
    let viewport = egui::ViewportBuilder::default().with_title("Halos Forge").with_icon(theme::app_icon_cached());
    // Started without a project: the window is just the New Project dialog, borderless
    // and centered; it becomes the editor window once a project is made or opened.
    let startup = app::project_arg().is_none();
    let viewport = if startup {
        viewport.with_inner_size(new_project::STARTUP_SIZE).with_decorations(false).with_resizable(false)
    } else {
        // Open filling the screen (taskbar stays visible); un-maximizing gives 1440×860.
        viewport.with_inner_size([1440.0, 860.0]).with_min_inner_size([960.0, 600.0]).with_maximized(true)
    };
    let options = eframe::NativeOptions { wgpu_options, viewport, centered: startup, ..Default::default() };
    eframe::run_native("Halos Forge", options, Box::new(|cc| Ok(Box::new(app::HalosApp::new(cc)))))
}
