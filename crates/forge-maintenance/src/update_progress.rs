use forge_components::tr;
use forge_update::DownloadProgress;

use forge_diagnostics::format_bytes;

const WHOLE_PERCENT: u8 = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct DownloadReadout {
    pub amount: String,
    pub fraction: Option<f32>,
}

fn whole_percent(progress: DownloadProgress) -> Option<u8> {
    let total = u128::from(progress.total);
    (total > 0).then(|| {
        let done = u128::from(progress.received.min(progress.total));
        let percent = done * u128::from(WHOLE_PERCENT) / total;
        u8::try_from(percent).unwrap_or(WHOLE_PERCENT)
    })
}

pub fn download_readout(progress: DownloadProgress) -> DownloadReadout {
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
    use crate::test_support::FORMAT_ISOLATES;
    use crate::test_support::install_language;

    fn readout(received: u64, total: u64) -> DownloadReadout {
        let readout = download_readout(DownloadProgress { received, total });
        DownloadReadout {
            amount: readout.amount.replace(FORMAT_ISOLATES, ""),
            ..readout
        }
    }

    mod download_readout {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::nothing_received(0, 100, "0%", 0.0)]
        #[case::under_one_percent(1, 1000, "0%", 0.0)]
        #[case::half(500, 1000, "50%", 0.5)]
        #[case::floored(999, 1000, "99%", 0.99)]
        #[case::full(1000, 1000, "100%", 1.0)]
        #[case::over_full(1500, 1000, "100%", 1.0)]
        #[case::near_max(u64::MAX - 1, u64::MAX, "99%", 0.99)]
        #[case::max(u64::MAX, u64::MAX, "100%", 1.0)]
        fn shows_floored_percent_capped_at_full_when_total_known(
            #[case] received: u64,
            #[case] total: u64,
            #[case] amount: &str,
            #[case] fraction: f32,
        ) {
            install_language(Language::En);

            assert_eq!(
                readout(received, total),
                DownloadReadout {
                    amount: amount.to_owned(),
                    fraction: Some(fraction),
                },
            );
        }

        #[rstest]
        #[case::nothing_received(0, "0 B")]
        #[case::kibibytes(2048, "2.0 KiB")]
        fn shows_received_bytes_without_bar_when_total_unknown(
            #[case] received: u64,
            #[case] amount: &str,
        ) {
            install_language(Language::En);

            assert_eq!(
                readout(received, 0),
                DownloadReadout {
                    amount: amount.to_owned(),
                    fraction: None,
                },
            );
        }
    }
}
