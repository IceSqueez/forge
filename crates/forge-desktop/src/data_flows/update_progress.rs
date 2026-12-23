use forge_components::tr;
use forge_update::DownloadProgress;

use crate::app::system_info::format_bytes;

const WHOLE_PERCENT: u8 = 100;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DownloadReadout {
    pub(crate) amount: String,
    pub(crate) fraction: Option<f32>,
}

fn whole_percent(progress: DownloadProgress) -> Option<u8> {
    let total = u128::from(progress.total);
    (total > 0).then(|| {
        let done = u128::from(progress.received.min(progress.total));
        let percent = done * u128::from(WHOLE_PERCENT) / total;
        u8::try_from(percent).unwrap_or(WHOLE_PERCENT)
    })
}

pub(crate) fn download_readout(progress: DownloadProgress) -> DownloadReadout {
    match whole_percent(progress) {
        Some(percent) => DownloadReadout {
            amount: tr!("update_download_percent", percent = percent),
            fraction: Some(f32::from(percent) / f32::from(WHOLE_PERCENT)),
        },
        None => DownloadReadout {
            amount: format_bytes(progress.received),
            fraction: None,
        },
    }
}
