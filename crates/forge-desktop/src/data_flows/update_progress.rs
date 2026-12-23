use forge_components::tr;
use forge_update::DownloadProgress;

use crate::diagnostics::system_info::format_bytes;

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

#[cfg(test)]
mod tests {
    use forge_storage::Language;
    use forge_update::DownloadProgress;

    use super::{DownloadReadout, download_readout};
    use crate::app::i18n::install_language;
    use crate::test_support::FORMAT_ISOLATES;

    fn readout(received: u64, total: u64) -> DownloadReadout {
        let readout = download_readout(DownloadProgress { received, total });
        DownloadReadout {
            amount: readout.amount.replace(FORMAT_ISOLATES, ""),
            ..readout
        }
    }

    #[test]
    fn a_known_total_reads_as_a_floored_whole_percent_capped_at_full() {
        install_language(Language::En);
        for (received, total, amount, fraction) in [
            (0, 100, "0%", 0.0),
            (1, 1000, "0%", 0.0),
            (500, 1000, "50%", 0.5),
            (999, 1000, "99%", 0.99),
            (1000, 1000, "100%", 1.0),
            (1500, 1000, "100%", 1.0),
            (u64::MAX - 1, u64::MAX, "99%", 0.99),
            (u64::MAX, u64::MAX, "100%", 1.0),
        ] {
            assert_eq!(
                readout(received, total),
                DownloadReadout {
                    amount: amount.to_owned(),
                    fraction: Some(fraction),
                },
                "{received}/{total}",
            );
        }
    }

    #[test]
    fn an_unknown_total_reads_as_received_bytes_without_a_bar() {
        install_language(Language::En);
        for (received, amount) in [(0, "0 B"), (2048, "2.0 KiB")] {
            assert_eq!(
                readout(received, 0),
                DownloadReadout {
                    amount: amount.to_owned(),
                    fraction: None,
                },
                "{received}",
            );
        }
    }
}
