use std::path::{Path, PathBuf};

use forge_storage::DATABASE_FILE_NAME;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ProcessReading {
    pub cpu_ticks: Option<u64>,
    pub main_thread_ticks: Option<u64>,
    pub rss_kib: Option<u64>,
    pub anonymous_kib: Option<u64>,
    pub fds: Option<u64>,
    pub threads: Option<u64>,
}

pub struct ProcessProbe {
    root: PathBuf,
}

impl ProcessProbe {
    pub fn new(pid: u32) -> Self {
        Self {
            root: PathBuf::from(format!("/proc/{pid}")),
        }
    }

    pub fn read(&self) -> ProcessReading {
        let pid_dir = self.root.file_name().map(PathBuf::from).unwrap_or_default();
        ProcessReading {
            cpu_ticks: read(&self.root.join("stat"))
                .as_deref()
                .and_then(stat_cpu_ticks),
            main_thread_ticks: read(&self.root.join("task").join(&pid_dir).join("stat"))
                .as_deref()
                .and_then(stat_cpu_ticks),
            rss_kib: read(&self.root.join("smaps_rollup"))
                .as_deref()
                .and_then(|text| numeric_field(text, "Rss:")),
            anonymous_kib: read(&self.root.join("smaps_rollup"))
                .as_deref()
                .and_then(|text| numeric_field(text, "Anonymous:")),
            fds: std::fs::read_dir(self.root.join("fd"))
                .ok()
                .map(|entries| entries.count() as u64),
            threads: read(&self.root.join("status"))
                .as_deref()
                .and_then(|text| numeric_field(text, "Threads:")),
        }
    }
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

pub fn stat_cpu_ticks(stat: &str) -> Option<u64> {
    let after_name = &stat[stat.rfind(')')? + 1..];
    let mut fields = after_name.split_whitespace();
    let utime: u64 = fields.nth(11)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime + stime)
}

pub fn numeric_field(text: &str, name: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix(name))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse().ok())
}

pub const CLOCK_TICKS_PER_SEC: f64 = 100.0;
const PERCENT_MILLIS_PER_SECOND: f64 = 100_000.0;

pub fn cpu_percent(before: Option<u64>, after: Option<u64>, elapsed_ms: u64) -> Option<f64> {
    let (before, after) = (before?, after?);
    if elapsed_ms == 0 || after < before {
        return None;
    }
    let seconds = (after - before) as f64 / CLOCK_TICKS_PER_SEC;
    Some(seconds * PERCENT_MILLIS_PER_SECOND / elapsed_ms as f64)
}

pub fn database_bytes(data_dir: &Path) -> Option<u64> {
    let main = std::fs::metadata(data_dir.join(DATABASE_FILE_NAME))
        .ok()?
        .len();
    let side = ["-wal", "-shm"]
        .iter()
        .filter_map(|suffix| {
            std::fs::metadata(data_dir.join(format!("{DATABASE_FILE_NAME}{suffix}"))).ok()
        })
        .map(|meta| meta.len())
        .sum::<u64>();
    Some(main + side)
}

pub fn load_average() -> Option<f64> {
    read(Path::new("/proc/loadavg"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod stat {
        use super::*;

        #[test]
        fn counts_ticks_after_parenthesised_command_name() {
            let stat = "4242 (forge (main) x) S 1 2 3 4 5 6 7 8 9 10 250 50 0 0 20 0 90";
            assert_eq!(stat_cpu_ticks(stat), Some(300));
        }

        #[rstest]
        #[case::empty("")]
        #[case::no_parentheses("4242 forge S 1")]
        #[case::truncated("4242 (forge) S 1 2 3")]
        #[case::non_numeric_ticks("4242 (forge) S 1 2 3 4 5 6 7 8 9 10 x 50")]
        fn yields_no_ticks_for(#[case] stat: &str) {
            assert_eq!(stat_cpu_ticks(stat), None);
        }
    }

    mod smaps {
        use super::*;

        const ROLLUP: &str = "Rss:              265812 kB\nPss_Anon:          79000 kB\nAnonymous:         81044 kB\n";

        #[rstest]
        #[case::rss("Rss:", Some(265_812))]
        #[case::anonymous_not_pss_anon("Anonymous:", Some(81_044))]
        #[case::absent("Swap:", None)]
        fn reads_field(#[case] name: &str, #[case] expected: Option<u64>) {
            assert_eq!(numeric_field(ROLLUP, name), expected);
        }
    }

    mod cpu_percent {
        use super::*;

        #[rstest]
        #[case::one_core(1, 100.0)]
        #[case::three_cores(3, 300.0)]
        fn from_ticks(#[case] cores: u64, #[case] expected: f64) {
            let ticks = CLOCK_TICKS_PER_SEC as u64 * cores;
            assert_eq!(cpu_percent(Some(0), Some(ticks), 1_000), Some(expected));
        }

        #[rstest]
        #[case::no_first_reading(None, Some(5), 1_000)]
        #[case::no_second_reading(Some(5), None, 1_000)]
        #[case::readings_out_of_order(Some(9), Some(5), 1_000)]
        #[case::no_elapsed_time(Some(5), Some(9), 0)]
        fn is_unknown_for(
            #[case] before: Option<u64>,
            #[case] after: Option<u64>,
            #[case] elapsed: u64,
        ) {
            assert_eq!(cpu_percent(before, after, elapsed), None);
        }
    }
}
