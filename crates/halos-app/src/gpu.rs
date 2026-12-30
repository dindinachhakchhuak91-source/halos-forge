//! Which graphics chip Halos draws with.
//!
//! The interface is drawn on the GPU the screen is plugged into. On a laptop that is
//! usually the integrated chip; on a desktop it is the graphics card the monitor is
//! connected to. Drawing on any other GPU means every frame is copied across to the
//! screen's GPU, which adds a frame of lag to everything that follows the mouse and
//! costs more power and memory.
//!
//! `WGPU_POWER_PREF=high` (or `low`) overrides the choice.

use eframe::wgpu;

/// Chooses the adapter for the window. Plugged into eframe's adapter selection.
pub fn pick_adapter(adapters: &[wgpu::Adapter], surface: Option<&wgpu::Surface<'_>>) -> Result<wgpu::Adapter, String> {
    let usable: Vec<&wgpu::Adapter> = adapters.iter().filter(|a| surface.is_none_or(|s| a.is_surface_supported(s))).collect();
    let infos: Vec<wgpu::AdapterInfo> = usable.iter().map(|a| a.get_info()).collect();
    let i = choose(&infos, wgpu::PowerPreference::from_env(), screen_gpu()).ok_or_else(|| "No graphics adapter can draw to this window".to_string())?;
    Ok(usable[i].clone())
}

/// Index of the adapter to use. Pure logic, so it can be tested without a GPU.
///
/// `forced`: a power preference from `WGPU_POWER_PREF`. `screen`: (vendor id, device
/// id) of the GPU driving the main screen, when it could be found.
fn choose(infos: &[wgpu::AdapterInfo], forced: Option<wgpu::PowerPreference>, screen: Option<(u32, u32)>) -> Option<usize> {
    use wgpu::{DeviceType as D, PowerPreference as P};
    // Among equals: the system's own graphics API first (DirectX 12 on Windows, Metal on
    // Mac), then Vulkan, then OpenGL. On Windows, DX12 drivers are the best maintained:
    // older Intel Vulkan drivers (e.g. igvk64.dll 30.0.101.1298) crash the app.
    let backend_rank = |i: &wgpu::AdapterInfo| match i.backend {
        wgpu::Backend::Dx12 | wgpu::Backend::Metal => 0u8,
        wgpu::Backend::Vulkan => 1,
        wgpu::Backend::Gl => 2,
        _ => 3,
    };
    let best = |rank: &dyn Fn(&wgpu::AdapterInfo) -> u8| (0..infos.len()).min_by_key(|&i| (rank(&infos[i]), backend_rank(&infos[i])));
    let by_type = |order: [D; 3]| move |i: &wgpu::AdapterInfo| order.iter().position(|t| *t == i.device_type).unwrap_or(order.len()) as u8;
    match (forced, screen) {
        (Some(P::HighPerformance), _) => best(&by_type([D::DiscreteGpu, D::IntegratedGpu, D::VirtualGpu])),
        (Some(P::LowPower), _) => best(&by_type([D::IntegratedGpu, D::DiscreteGpu, D::VirtualGpu])),
        (_, Some((vendor, device))) => {
            let on_screen = |i: &wgpu::AdapterInfo| u8::from(!(i.vendor == vendor && i.device == device));
            // Falls through to the next best adapter if the screen's GPU can't draw.
            best(&|i| on_screen(i) * 4 + by_type([D::IntegratedGpu, D::DiscreteGpu, D::VirtualGpu])(i))
        }
        // Screen's GPU unknown: integrated first, which is right on most laptops and
        // the only choice on most desktops (where the integrated chip is usually off).
        _ => best(&by_type([D::IntegratedGpu, D::DiscreteGpu, D::VirtualGpu])),
    }
}

/// (vendor id, device id) of the GPU the main screen is plugged into.
#[cfg(windows)]
pub fn screen_gpu() -> Option<(u32, u32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    // SAFETY: plain DXGI/GDI queries; every COM object is reference-counted by the crate.
    unsafe {
        // Halos opens maximized on the main screen.
        let primary = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        // A GPU with no screens attached (e.g. a laptop's discrete GPU) lists no outputs.
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else { break };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                if output.GetDesc().is_ok_and(|d| d.Monitor == primary) {
                    let desc = adapter.GetDesc1().ok()?;
                    return Some((desc.VendorId, desc.DeviceId));
                }
            }
        }
        None
    }
}

#[cfg(not(windows))]
pub fn screen_gpu() -> Option<(u32, u32)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::{Backend, DeviceType};

    fn info(name: &str, vendor: u32, device: u32, device_type: DeviceType, backend: Backend) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo { name: name.into(), vendor, device, device_type, backend, ..dummy() }
    }

    fn dummy() -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: String::new(),
            vendor: 0,
            device: 0,
            device_type: DeviceType::Other,
            device_pci_bus_id: String::new(),
            driver: String::new(),
            driver_info: String::new(),
            backend: Backend::Noop,
            subgroup_min_size: 0,
            subgroup_max_size: 0,
            transient_saves_memory: None,
            limit_bucket: None,
        }
    }

    const INTEL: (u32, u32) = (0x8086, 0x46a3);
    const NVIDIA: (u32, u32) = (0x10de, 0x25a9);

    fn hybrid() -> Vec<wgpu::AdapterInfo> {
        vec![
            // wgpu lists Vulkan adapters before DX12 ones.
            info("RTX (Vulkan)", NVIDIA.0, NVIDIA.1, DeviceType::DiscreteGpu, Backend::Vulkan),
            info("UHD (Vulkan)", INTEL.0, INTEL.1, DeviceType::IntegratedGpu, Backend::Vulkan),
            info("RTX", NVIDIA.0, NVIDIA.1, DeviceType::DiscreteGpu, Backend::Dx12),
            info("UHD", INTEL.0, INTEL.1, DeviceType::IntegratedGpu, Backend::Dx12),
            info("UHD (GL)", INTEL.0, INTEL.1, DeviceType::IntegratedGpu, Backend::Gl),
        ]
    }

    #[test]
    fn laptop_uses_the_chip_driving_the_screen() {
        assert_eq!(choose(&hybrid(), None, Some(INTEL)), Some(3), "integrated, DX12 over Vulkan and GL");
    }

    #[test]
    fn desktop_with_monitor_on_the_card_uses_the_card() {
        // Integrated graphics still on, but the monitor is plugged into the card.
        assert_eq!(choose(&hybrid(), None, Some(NVIDIA)), Some(2));
    }

    #[test]
    fn env_override_wins() {
        assert_eq!(choose(&hybrid(), Some(wgpu::PowerPreference::HighPerformance), Some(INTEL)), Some(2));
        assert_eq!(choose(&hybrid(), Some(wgpu::PowerPreference::LowPower), Some(NVIDIA)), Some(3));
    }

    #[test]
    fn unknown_screen_gpu_or_no_match_still_picks_one() {
        assert_eq!(choose(&hybrid(), None, None), Some(3));
        assert_eq!(choose(&hybrid(), None, Some((0x1002, 1))), Some(3), "unlisted GPU: fall back to integrated");
        let only_card = vec![info("RTX", NVIDIA.0, NVIDIA.1, DeviceType::DiscreteGpu, Backend::Vulkan)];
        assert_eq!(choose(&only_card, None, Some(INTEL)), Some(0));
        assert_eq!(choose(&[], None, Some(INTEL)), None);
    }

    /// On this machine: prints which GPU drives the main screen (run with --nocapture).
    #[test]
    fn finds_the_screen_gpu_here() {
        let gpu = screen_gpu();
        println!("screen GPU (vendor, device): {gpu:x?}");
        #[cfg(windows)]
        assert!(gpu.is_some(), "a Windows desktop always has a GPU driving its main screen");
    }
}
