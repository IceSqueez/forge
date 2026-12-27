use std::net::{Ipv4Addr, SocketAddr};

use crate::EmulatorError;

const CONTROL_PATH: &str = "/ws/v1/";
const CONFIG_DOCUMENT: &str = "config.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageEndpoint {
    authority: String,
    overlay_token: String,
}

impl PageEndpoint {
    pub fn loopback(port: u16, overlay_token: &str) -> Result<Self, EmulatorError> {
        if port == 0 {
            return Err(EmulatorError::ZeroPort);
        }
        Ok(Self {
            authority: SocketAddr::from((Ipv4Addr::LOCALHOST, port)).to_string(),
            overlay_token: overlay_token.to_owned(),
        })
    }

    pub fn origin(&self) -> String {
        format!("http://{}", self.authority)
    }

    pub fn config_url(&self, identity: &str) -> String {
        format!(
            "{}{CONFIG_DOCUMENT}",
            forge_server::overlay_page_url(&self.origin(), &self.overlay_token, identity)
        )
    }

    pub fn socket_url(&self) -> String {
        format!("ws://{}{CONTROL_PATH}", self.authority)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint() -> PageEndpoint {
        PageEndpoint::loopback(41234, "fgo_page").expect("a non-zero port")
    }

    mod page_address {
        use super::*;

        #[test]
        fn origin_matches_generated_browser_source() {
            assert_eq!(endpoint().origin(), "http://127.0.0.1:41234");
        }

        #[test]
        fn config_url_matches_generated_browser_source() {
            assert_eq!(
                endpoint().config_url("alert-box"),
                "http://127.0.0.1:41234/overlays/fgo_page/alert-box/config.json"
            );
        }

        #[test]
        fn socket_url_matches_generated_browser_source() {
            assert_eq!(endpoint().socket_url(), "ws://127.0.0.1:41234/ws/v1/");
        }

        #[test]
        fn refuses_port_zero() {
            assert!(matches!(
                PageEndpoint::loopback(0, "fgo_page"),
                Err(EmulatorError::ZeroPort)
            ));
        }
    }
}
