use super::*;
use forge_components::design_rems;

use forge_components::{
    ActivePresentation, Density, FONT_XS, ForgePalette, Icon, Spacing, error_row,
    ghost_button_with_icon, icon, setting_block, spacing, tr,
};
use forge_server::ServerSettings;
use gpui::{App, ClickEvent, Context, Focusable, Rems, Window, div, px};

use forge_server_console::restart_ignoring_disabled;
use forge_ui_base::RepoFailure;

const ORIGINS_PERSIST_CONTEXT: &str = "websocket additional origins";
const WARNING_GLYPH: Rems = design_rems(12.0);

impl SettingsWebSocketView {
    pub(super) fn attach_origins_blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.origins_input.focus_handle(cx);
        self.origins_blur = Some(cx.on_blur(&handle, window, |this, _window, cx| {
            this.commit_origins(cx);
        }));
    }

    pub(super) fn clear_origins_error(&mut self, cx: &mut Context<Self>) {
        if self.origins_error.is_none() {
            return;
        }
        self.origins_error = None;
        self.origins_input
            .update(cx, |i, cx| i.set_invalid(false, cx));
        cx.notify();
    }

    fn origins_editable(&self) -> bool {
        self.settings_loaded() && !self.additional_origins_unreadable
    }

    pub(super) fn commit_origins(&mut self, cx: &mut Context<Self>) {
        if !self.origins_editable() {
            return;
        }
        let raw = self.origins_input.read(cx).content().to_owned();
        match parse_origins(&raw) {
            Ok(origins) => {
                self.origins_error = None;
                self.origins_input
                    .update(cx, |i, cx| i.set_invalid(false, cx));
                self.origins_input
                    .update(cx, |i, cx| i.set_content(origins.join("\n"), cx));
                if origins == self.additional_origins {
                    cx.notify();
                    return;
                }
                let prev = std::mem::replace(&mut self.additional_origins, origins.clone());
                let repo = self.backend.settings_repo();
                self.persist_field(
                    prev,
                    |this, prev, cx| {
                        this.origins_input
                            .update(cx, |i, cx| i.set_content(prev.join("\n"), cx));
                        this.additional_origins = prev;
                    },
                    AfterSave::ReloadServer,
                    async move {
                        ServerSettings::save_additional_origins(repo.as_ref(), &origins)
                            .await
                            .map_err(RepoFailure::from)
                    },
                    cx,
                );
            }
            Err(RejectedOrigin(rejected)) => {
                self.origins_error = Some(rejected.into());
                self.origins_input
                    .update(cx, |i, cx| i.set_invalid(true, cx));
                cx.notify();
            }
        }
    }

    pub(super) fn persist_origins_on_release(&mut self, cx: &mut App) {
        if !self.origins_editable() {
            return;
        }
        let raw = self.origins_input.read(cx).content().to_owned();
        let Ok(origins) = parse_origins(&raw) else {
            return;
        };
        if origins == self.additional_origins {
            return;
        }
        let repo = self.backend.settings_repo();
        let reload = self.running || self.restarting;
        let server = self.server.clone().filter(|_| reload);
        forge_ui_base::detached(&self.rt_handle, ORIGINS_PERSIST_CONTEXT, async move {
            ServerSettings::save_additional_origins(repo.as_ref(), &origins)
                .await
                .map_err(RepoFailure::from)?;
            if let Some(handle) = server {
                restart_ignoring_disabled(&handle).await?;
            }
            Ok::<(), RepoFailure>(())
        });
    }

    pub(super) fn origins_section(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.additional_origins_unreadable {
            return setting_block(
                tr!("settings_ws_origins_section_title"),
                Some(tr!("settings_ws_origins_subtitle").into()),
                error_row(tr!("settings_ws_origins_unreadable"), palette, density, cx),
                palette,
                density,
                cx,
            );
        }
        let apply =
            ghost_button_with_icon(Icon::Check, tr!("settings_ws_origins_apply_btn"), palette)
                .on_click(
                    "settings-ws-origins-apply",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.commit_origins(cx)),
                );

        let mut footer = div()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density));

        if let Some(rejected) = &self.origins_error {
            footer = footer.child(
                div()
                    .flex()
                    .min_w(px(0.0))
                    .items_center()
                    .gap(spacing(Spacing::Xxs, density))
                    .child(icon(Icon::AlertTriangle, WARNING_GLYPH, palette.danger))
                    .child(
                        div()
                            .flex_none()
                            .font_family(cx.body_family())
                            .text_size(FONT_XS)
                            .text_color(palette.danger)
                            .child(tr!("settings_ws_origins_invalid")),
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .text_ellipsis()
                            .font_family(cx.mono_family())
                            .text_size(FONT_XS)
                            .text_color(palette.danger)
                            .child(rejected.clone()),
                    ),
            );
        }

        setting_block(
            tr!("settings_ws_origins_section_title"),
            Some(tr!("settings_ws_origins_subtitle").into()),
            div()
                .flex()
                .flex_col()
                .gap(spacing(Spacing::Xs, density))
                .child(self.origins_input.clone())
                .child(footer.child(div().flex_1().min_w(px(0.0))).child(apply)),
            palette,
            density,
            cx,
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
struct RejectedOrigin(String);

fn parse_origins(raw: &str) -> Result<Vec<String>, RejectedOrigin> {
    let mut accepted: Vec<String> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(origin) = normalize_origin(trimmed) else {
            return Err(RejectedOrigin(trimmed.to_owned()));
        };
        if !accepted.contains(&origin) {
            accepted.push(origin);
        }
    }
    Ok(accepted)
}

fn normalize_origin(raw: &str) -> Option<String> {
    let lowered = raw.trim().to_ascii_lowercase();
    let authority = lowered
        .strip_prefix("http://")
        .or_else(|| lowered.strip_prefix("https://"))?;
    let (host, port) = split_host_port(authority)?;
    if !host_is_valid(host) {
        return None;
    }
    if let Some(port) = port
        && !port.parse::<u16>().is_ok_and(|p| p > 0)
    {
        return None;
    }
    Some(lowered)
}

fn split_host_port(authority: &str) -> Option<(&str, Option<&str>)> {
    if authority.starts_with('[') {
        let close = authority.find(']')?;
        let host = &authority[..=close];
        let tail = &authority[close + 1..];
        return match tail {
            "" => Some((host, None)),
            _ => Some((host, Some(tail.strip_prefix(':')?))),
        };
    }
    match authority.split_once(':') {
        Some((_, port)) if port.contains(':') => None,
        Some((host, port)) => Some((host, Some(port))),
        None => Some((authority, None)),
    }
}

pub(crate) fn host_is_valid(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return !inner.is_empty()
            && inner
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.');
    }
    !host.starts_with('.')
        && !host.ends_with('.')
        && host.split('.').all(|label| {
            !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod host_is_valid {
        use super::*;

        #[rstest]
        #[case::name("localhost")]
        #[case::hyphen_labels("a-b.test")]
        #[case::ipv4("127.0.0.1")]
        #[case::ipv6("[::1]")]
        fn accepts(#[case] host: &'static str) {
            assert!(host_is_valid(host));
        }

        #[rstest]
        #[case::empty_label("a..b")]
        #[case::leading_dot(".a.test")]
        #[case::trailing_dot("a.test.")]
        #[case::underscore("a_b.test")]
        #[case::space("exa mple.com")]
        #[case::user_info("user@a.test")]
        #[case::non_ascii("зірка.test")]
        #[case::empty_brackets("[]")]
        #[case::non_hex_ipv6("[zz::1]")]
        fn refuses(#[case] host: &'static str) {
            assert!(!host_is_valid(host));
        }
    }

    mod normalize_origin {
        use super::*;

        #[rstest]
        #[case::localhost("http://localhost", "http://localhost")]
        #[case::upper_https("HTTPS://Overlay.Example.COM", "https://overlay.example.com")]
        #[case::hyphen_port("http://a-b.test:8080", "http://a-b.test:8080")]
        #[case::ipv4_max_port("http://127.0.0.1:65535", "http://127.0.0.1:65535")]
        #[case::ipv6("http://[::1]", "http://[::1]")]
        #[case::ipv6_upper_port("https://[FE80::1]:443", "https://[fe80::1]:443")]
        #[case::padded("  http://spaced.test  ", "http://spaced.test")]
        fn keeps_lowercased(#[case] typed: &'static str, #[case] stored: &'static str) {
            assert_eq!(normalize_origin(typed).as_deref(), Some(stored));
        }

        #[rstest]
        #[case::no_scheme("localhost")]
        #[case::ftp_scheme("ftp://a.test")]
        #[case::no_host("http://")]
        #[case::ipv6_empty_port("http://[::1]:")]
        #[case::ipv6_unclosed("http://[::1")]
        #[case::ipv6_port_without_colon("http://[::1]8080")]
        #[case::invalid_host("http://a_b.test")]
        #[case::trailing_slash("http://a.test/")]
        #[case::path("http://a.test/path")]
        #[case::empty_port("http://a.test:")]
        #[case::zero_port("http://a.test:0")]
        #[case::port_over_max("http://a.test:65536")]
        #[case::two_ports("http://a.test:80:81")]
        #[case::named_port("http://a.test:http")]
        fn refuses(#[case] bad: &'static str) {
            assert_eq!(normalize_origin(bad), None);
        }

        #[rstest]
        #[case::upper_port("HTTP://A.Test:81")]
        #[case::ipv6_port("https://[FE80::1]:443")]
        #[case::bare("http://x")]
        fn is_idempotent(#[case] typed: &'static str) {
            let once = normalize_origin(typed).expect("a valid origin");

            assert_eq!(normalize_origin(&once).as_deref(), Some(once.as_str()));
        }
    }

    mod parse_origins {
        use super::*;

        #[test]
        fn skips_blank_lines() {
            assert_eq!(
                parse_origins("\n   \nhttp://a.test\r\n\n"),
                Ok(vec!["http://a.test".to_owned()])
            );
        }

        #[test]
        fn dedupes_after_normalizing() {
            assert_eq!(
                parse_origins("http://b.test\n  HTTP://B.test "),
                Ok(vec!["http://b.test".to_owned()])
            );
        }

        #[test]
        fn keeps_typed_order() {
            assert_eq!(
                parse_origins("http://b.test\nhttp://a.test"),
                Ok(vec!["http://b.test".to_owned(), "http://a.test".to_owned()])
            );
        }

        #[test]
        fn refuses_list_naming_first_bad_line_as_typed() {
            let raw = "http://ok.test\n  Not An Origin \nalso bad";

            assert_eq!(
                parse_origins(raw),
                Err(RejectedOrigin("Not An Origin".to_owned()))
            );
        }
    }
}
