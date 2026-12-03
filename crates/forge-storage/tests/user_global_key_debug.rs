use forge_storage::UserGlobalKey;
use forge_types::PlatformId;

const VIEWER_ID: &str = "viewer-id-418";
const LOGIN: &str = "viewer-login-418";

#[test]
fn debug_of_a_user_global_key_hides_the_viewer_id_and_login() {
    for (key, secret) in [
        (
            UserGlobalKey::for_viewer("bc", PlatformId::Kick, VIEWER_ID, "points"),
            VIEWER_ID,
        ),
        (UserGlobalKey::for_login("bc", LOGIN, "points"), LOGIN),
    ] {
        let rendered = format!("{key:?}");

        assert!(!rendered.contains(secret), "{rendered}");
    }
}
