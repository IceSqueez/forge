use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use forge_update::{
    InstallEnvironment, InstallKind, InstallLayout, ManualReason, UpdatableInstall,
    classify_install,
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};

pub const PREVIOUS_INSTANCE_FLAG: &str = "--forge-restore-after";

const PREVIOUS_EXIT_POLL: Duration = Duration::from_millis(100);
const PREVIOUS_EXIT_WAITS: u32 = 100;

const MAC_OPEN_PROGRAM: &str = "open";
const MAC_OPEN_NEW_INSTANCE: &str = "-n";
const MAC_OPEN_FORWARD_ARGS: &str = "--args";

enum RelaunchTarget {
    AppBundle(PathBuf),
    Executable(PathBuf),
}

pub(crate) fn relaunch_after_exit() {
    let Some(target) = relaunch_target() else {
        tracing::warn!("forge could not find its own executable; restart it by hand");
        return;
    };
    let mut command = match target {
        RelaunchTarget::AppBundle(bundle) => {
            let mut open = Command::new(MAC_OPEN_PROGRAM);
            open.arg(MAC_OPEN_NEW_INSTANCE)
                .arg(bundle)
                .arg(MAC_OPEN_FORWARD_ARGS);
            open
        }
        RelaunchTarget::Executable(program) => Command::new(program),
    };
    let previous = std::process::id();
    command
        .arg(PREVIOUS_INSTANCE_FLAG)
        .arg(previous.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match command.spawn() {
        Ok(child) => tracing::info!(
            previous,
            relaunched = child.id(),
            "forge relaunched to finish the restore"
        ),
        Err(error) => tracing::warn!(
            error = %error,
            "forge could not relaunch itself; the restore finishes at the next start"
        ),
    }
}

fn relaunch_target() -> Option<RelaunchTarget> {
    let env = InstallEnvironment::current()?;
    Some(match classify_install(&env) {
        InstallKind::Updatable(UpdatableInstall {
            layout: InstallLayout::MacAppBundle,
            target,
        }) => RelaunchTarget::AppBundle(target),
        InstallKind::Updatable(UpdatableInstall { target, .. }) => {
            RelaunchTarget::Executable(target)
        }
        InstallKind::ManualOnly(ManualReason::ReadOnlyLocation) => {
            RelaunchTarget::Executable(env.appimage.unwrap_or(env.executable))
        }
        InstallKind::ManualOnly(_) => RelaunchTarget::Executable(env.executable),
    })
}

pub fn previous_instance(args: impl IntoIterator<Item = String>) -> Option<u32> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == PREVIOUS_INSTANCE_FLAG {
            return args.next()?.parse().ok();
        }
    }
    None
}

pub fn await_previous_exit(previous: u32) -> bool {
    let pid = Pid::from_u32(previous);
    exits_within(
        PREVIOUS_EXIT_WAITS,
        || is_running(pid),
        || std::thread::sleep(PREVIOUS_EXIT_POLL),
    )
}

fn exits_within(waits: u32, mut is_running: impl FnMut() -> bool, mut wait: impl FnMut()) -> bool {
    for _ in 0..waits {
        if !is_running() {
            return true;
        }
        wait();
    }
    !is_running()
}

fn is_running(pid: Pid) -> bool {
    let Ok(mut system) = System::new() else {
        return false;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    system
        .process(pid)
        .is_some_and(|process| process.status() != ProcessStatus::Zombie)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use rstest::rstest;
    use sysinfo::Pid;

    use super::{PREVIOUS_INSTANCE_FLAG, exits_within, is_running, previous_instance};

    fn previous(args: &[&str]) -> Option<u32> {
        previous_instance(args.iter().map(|arg| (*arg).to_owned()))
    }

    mod previous_instance {
        use super::*;

        #[rstest]
        #[case::alone(&[PREVIOUS_INSTANCE_FLAG, "4242"], 4242)]
        #[case::after_other_args(&["--screen", "home", PREVIOUS_INSTANCE_FLAG, "17"], 17)]
        #[case::before_other_args(&[PREVIOUS_INSTANCE_FLAG, "17", "--screen", "home"], 17)]
        #[case::max_pid(&[PREVIOUS_INSTANCE_FLAG, "4294967295"], u32::MAX)]
        fn reads_value_after_flag(#[case] args: &[&str], #[case] expected: u32) {
            assert_eq!(previous(args), Some(expected));
        }

        #[rstest]
        #[case::no_args(&[])]
        #[case::no_flag(&["--screen", "home"])]
        #[case::flag_without_value(&[PREVIOUS_INSTANCE_FLAG])]
        #[case::non_numeric(&[PREVIOUS_INSTANCE_FLAG, "forge"])]
        #[case::empty_value(&[PREVIOUS_INSTANCE_FLAG, ""])]
        #[case::negative(&[PREVIOUS_INSTANCE_FLAG, "-1"])]
        #[case::over_max_pid(&[PREVIOUS_INSTANCE_FLAG, "4294967296"])]
        #[case::bare_pid(&["4242"])]
        fn none_for_unusable_pid(#[case] args: &[&str]) {
            assert_eq!(previous(args), None);
        }
    }

    mod exits_within {
        use super::*;

        fn wait(running_checks: u32, waits: u32) -> (bool, u32) {
            let checks = Cell::new(0);
            let waited_for = Cell::new(0);

            let outcome = exits_within(
                waits,
                || {
                    checks.set(checks.get() + 1);
                    checks.get() <= running_checks
                },
                || waited_for.set(waited_for.get() + 1),
            );
            (outcome, waited_for.get())
        }

        #[rstest]
        #[case::already_gone(0, 3, 0)]
        #[case::gone_after_one_wait(1, 3, 1)]
        #[case::gone_at_last_wait(3, 3, 3)]
        #[case::zero_budget_already_gone(0, 0, 0)]
        fn reports_exit_as_soon_as_probe_sees_it(
            #[case] running_checks: u32,
            #[case] waits: u32,
            #[case] waited: u32,
        ) {
            assert_eq!(wait(running_checks, waits), (true, waited));
        }

        #[rstest]
        #[case::one_check_past_budget(4, 3)]
        #[case::never_exits(u32::MAX, 3)]
        #[case::zero_budget_never_exits(u32::MAX, 0)]
        fn gives_up_at_budget_when_process_keeps_running(
            #[case] running_checks: u32,
            #[case] waits: u32,
        ) {
            assert_eq!(wait(running_checks, waits), (false, waits));
        }
    }

    mod is_running {
        use super::*;

        #[test]
        fn true_for_own_process() {
            assert!(is_running(Pid::from_u32(std::process::id())));
        }
    }
}
