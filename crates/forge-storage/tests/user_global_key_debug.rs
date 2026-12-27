use forge_storage::UserGlobalKey;
use forge_types::PlatformId;
use rstest::rstest;

const VIEWER_ID: &str = "viewer-id-418";
const LOGIN: &str = "viewer-login-418";

mod user_global_key {
    use super::*;

    #[rstest]
    #[case::for_viewer(
        UserGlobalKey::for_viewer("bc", PlatformId::Kick, VIEWER_ID, "points"),
        VIEWER_ID
    )]
    #[case::for_login(UserGlobalKey::for_login("bc", LOGIN, "points"), LOGIN)]
    fn debug_omits_identity(#[case] key: UserGlobalKey, #[case] identity: &str) {
        assert!(!format!("{key:?}").contains(identity));
    }
}
