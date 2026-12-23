use gpui::{App, Window};

use crate::diagnostics::system_info::{DisplaySize, GpuFacts, WindowFacts};

pub(crate) fn read_window_facts(window: &Window, cx: &App) -> WindowFacts {
    let gpu = window.gpu_specs().map(|specs| GpuFacts {
        device: specs.device_name,
        driver: specs.driver_name,
        driver_info: specs.driver_info,
        software_emulated: specs.is_software_emulated,
    });
    let displays = cx
        .displays()
        .iter()
        .map(|display| {
            let size = display.bounds().size;
            DisplaySize {
                width: u32::from(size.width),
                height: u32::from(size.height),
            }
        })
        .collect();
    WindowFacts {
        gpu,
        displays,
        scale_factor: Some(window.scale_factor()),
    }
}
