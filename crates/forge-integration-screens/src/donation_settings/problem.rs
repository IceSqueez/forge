use forge_components::tr;
pub(crate) use forge_platform_core::TokenProblem;

pub(crate) fn problem_message(problem: &TokenProblem, service: &str) -> String {
    match problem {
        TokenProblem::Missing => tr!("donation_token_problem_missing"),
        TokenProblem::Malformed => tr!("donation_token_problem_malformed"),
        TokenProblem::Rejected => tr!("donation_token_problem_rejected", service = service),
        TokenProblem::ProfileIncomplete => tr!("donation_token_problem_profile_incomplete"),
        TokenProblem::NoJarPicked => tr!("donation_token_problem_no_jar"),
        TokenProblem::JarNotFound => tr!("donation_token_problem_jar_not_found"),
        TokenProblem::CoolingDown {
            retry_after_secs: 0,
        } => tr!(
            "donation_token_problem_cooling_down_soon",
            service = service
        ),
        TokenProblem::CoolingDown { retry_after_secs } => tr!(
            "donation_token_problem_cooling_down",
            service = service,
            seconds = i64::from(*retry_after_secs)
        ),
        TokenProblem::Unreachable => tr!("donation_token_problem_unreachable", service = service),
        TokenProblem::ServiceError { status } => tr!(
            "donation_token_problem_service_error",
            service = service,
            status = i64::from(*status)
        ),
        TokenProblem::UnreadableAnswer => {
            tr!("donation_token_problem_unreadable", service = service)
        }
        TokenProblem::StorageFailed => tr!("donation_token_problem_storage"),
        TokenProblem::Local => tr!("donation_token_problem_local"),
    }
}
