use super::clients_section::SUBSCRIBE_ALL_LABEL;
use super::overlay_section::{OverlayListing, is_html_path, scan_overlay_root};
use super::polling::{
    ServerPoll, client_row_from_snapshot, count_recent_clients, subscription_chip,
};
use super::*;
use forge_components::ToastKind;
use forge_overlay::MARKUP_FILE;
use forge_overlay::RESERVED_DIRECTORY;
use forge_server::BandwidthSnapshot;
use forge_server::{ConnectedClientSnapshot, EventFilterSnapshot, ServerSnapshot};
use forge_server::{overlay_file_url, overlay_origin, overlay_page_url};
use gpui::{Entity, TestAppContext};
use rstest::rstest;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::test_support::install_language;
use crate::test_support::{
    install_presentation, pump_until, runtime, stopped_server_hosting, test_backend,
};
use forge_storage::Language;

const WILDCARD_BIND: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), 9515);
const ROUTABLE_HOST: &str = "192.168.1.5";
const OVERLAY_DIR: &str = "alerts";
const PLAIN_DIR: &str = "assets";
const LOOSE_PAGE: &str = "legacy.html";
const OVERLAY_TOKEN: &str = "fgo_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_abcde";
const ROTATED_TOKEN: &str = "fgo_ZyXwVuTsRqPoNmLkJiHgFeDcBa9876543210_-edcba";

fn serverless_console(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
) -> Entity<ServerConsoleView> {
    let (backend, _writes) = test_backend();
    cx.update(|cx| {
        crate::server_link_token::publish_link_token(forge_types::Secret::new(OVERLAY_TOKEN), cx)
    });
    cx.new(|cx| {
        ServerConsoleView::new(
            None,
            rt.handle().clone(),
            backend.credentials_repo(),
            backend.settings_repo(),
            cx,
        )
    })
}

fn dir_entry(name: &str, overlay: bool) -> OwnedOverlayEntry {
    OwnedOverlayEntry {
        name: name.to_owned(),
        kind: OwnedOverlayKind::Dir { overlay },
        size_bytes: 0,
        child_count: 1,
    }
}

fn file_entry(name: &str) -> OwnedOverlayEntry {
    OwnedOverlayEntry {
        name: name.to_owned(),
        kind: OwnedOverlayKind::File {
            html: is_html_path(std::path::Path::new(name)),
        },
        size_bytes: 512,
        child_count: 0,
    }
}

fn serve(view: &mut ServerConsoleView, entries: Vec<OwnedOverlayEntry>) {
    view.lifecycle.running = true;
    view.lifecycle.bind_address = Some(WILDCARD_BIND);
    view.lifecycle.routable_host = Some(ROUTABLE_HOST.to_owned());
    view.overlay.entries = entries;
}

fn listing_poll(entries: Vec<OwnedOverlayEntry>) -> ServerPoll {
    ServerPoll {
        snapshot: ServerSnapshot {
            uptime_seconds: 0,
            connected_clients: Vec::new(),
            bandwidth: BandwidthSnapshot {
                outbound_bytes_per_second: 0,
                outbound_bytes_total: 0,
                peak_outbound_bytes_per_second: 0,
            },
            aggregate_events_per_second: 0.0,
            http_requests_total: 0,
            events_out_total: 0,
            dropped_events_total: 0,
        },
        bind_address: Some(WILDCARD_BIND),
        overlay: Some(OverlayListing {
            root: "/overlays".to_owned(),
            entries,
        }),
    }
}

fn origin() -> String {
    overlay_origin(WILDCARD_BIND, Some(ROUTABLE_HOST))
}

fn page_url(token: &str, name: &str) -> String {
    overlay_page_url(&origin(), token, name)
}

fn file_url(token: &str, name: &str) -> String {
    overlay_file_url(&origin(), token, name)
}

const FIRST_UNREGISTERED_CLIENT: u64 = 1 << 32;
static NEXT_CLIENT: AtomicU64 = AtomicU64::new(FIRST_UNREGISTERED_CLIENT);

fn snapshot_client(
    identification: &str,
    events_per_second: f32,
    uptime_seconds: i64,
) -> ConnectedClientSnapshot {
    ConnectedClientSnapshot {
        id: ClientId(NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)),
        identification: identification.to_owned(),
        remote_addr: "203.0.113.10".to_owned(),
        client_type: "obs_browser".to_owned(),
        subscriptions: Vec::new(),
        events_per_second,
        uptime_seconds,
    }
}

fn filter(source: &str, kind: &str) -> EventFilterSnapshot {
    EventFilterSnapshot {
        source: (source != "*").then(|| source.parse().unwrap()),
        kind: (kind != "*").then(|| kind.to_owned()),
    }
}

mod browser_source {
    use super::*;

    #[gpui::test]
    fn defaults_to_overlay_directory_ahead_of_loose_page(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = serverless_console(cx, &rt);

        let url = view.update(cx, |this, _| {
            serve(
                this,
                vec![
                    dir_entry(PLAIN_DIR, false),
                    dir_entry(OVERLAY_DIR, true),
                    file_entry(LOOSE_PAGE),
                ],
            );
            this.browser_source_url()
        });

        assert_eq!(url, Some(page_url(OVERLAY_TOKEN, OVERLAY_DIR)));
    }

    #[gpui::test]
    fn picked_file_replaces_default_directory(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = serverless_console(cx, &rt);

        let url = view.update(cx, |this, cx| {
            serve(
                this,
                vec![dir_entry(OVERLAY_DIR, true), file_entry(LOOSE_PAGE)],
            );
            this.select_overlay_entry(LOOSE_PAGE.to_owned(), cx);
            this.browser_source_url()
        });

        assert_eq!(url, Some(file_url(OVERLAY_TOKEN, LOOSE_PAGE)));
    }

    #[rstest]
    #[case::plain_dir(PLAIN_DIR)]
    #[case::reserved_dir(RESERVED_DIRECTORY)]
    fn ignores_pick_of_directory_without_entry_document(#[case] unhostable: &str) {
        let mut cx = TestAppContext::single();
        let rt = runtime();
        let view = serverless_console(&mut cx, &rt);

        let url = view.update(&mut cx, |this, cx| {
            serve(
                this,
                vec![dir_entry(unhostable, false), dir_entry(OVERLAY_DIR, true)],
            );
            this.select_overlay_entry(unhostable.to_owned(), cx);
            this.browser_source_url()
        });

        assert_eq!(url, Some(page_url(OVERLAY_TOKEN, OVERLAY_DIR)));
    }

    #[rstest]
    #[case::entry_inserted_ahead(vec![
        file_entry("intro.html"),
        dir_entry(OVERLAY_DIR, true),
        file_entry(LOOSE_PAGE),
    ])]
    #[case::listing_reordered(vec![file_entry(LOOSE_PAGE), dir_entry(OVERLAY_DIR, true)])]
    fn pick_survives_rescan_that_shifts_its_position(#[case] rescan: Vec<OwnedOverlayEntry>) {
        let mut cx = TestAppContext::single();
        let rt = runtime();
        let view = serverless_console(&mut cx, &rt);

        let url = view.update(&mut cx, |this, cx| {
            serve(
                this,
                vec![dir_entry(OVERLAY_DIR, true), file_entry(LOOSE_PAGE)],
            );
            this.select_overlay_entry(LOOSE_PAGE.to_owned(), cx);
            this.apply_poll(listing_poll(rescan));
            this.browser_source_url()
        });

        assert_eq!(url, Some(file_url(OVERLAY_TOKEN, LOOSE_PAGE)));
    }

    #[gpui::test]
    fn vanished_pick_falls_back_to_default(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = serverless_console(cx, &rt);

        let url = view.update(cx, |this, cx| {
            serve(
                this,
                vec![
                    dir_entry(OVERLAY_DIR, true),
                    file_entry(LOOSE_PAGE),
                    file_entry("spare.html"),
                ],
            );
            this.select_overlay_entry("spare.html".to_owned(), cx);
            this.apply_poll(listing_poll(vec![
                file_entry(LOOSE_PAGE),
                dir_entry(OVERLAY_DIR, true),
            ]));
            this.browser_source_url()
        });

        assert_eq!(url, Some(page_url(OVERLAY_TOKEN, OVERLAY_DIR)));
    }

    #[gpui::test]
    fn copy_uses_picked_entry_after_rescan(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = serverless_console(cx, &rt);
        cx.update(|cx| cx.set_global(forge_components::Toasts::new()));

        view.update(cx, |this, cx| {
            serve(
                this,
                vec![dir_entry(OVERLAY_DIR, true), file_entry(LOOSE_PAGE)],
            );
            this.select_overlay_entry(LOOSE_PAGE.to_owned(), cx);
            this.apply_poll(listing_poll(vec![
                file_entry("intro.html"),
                dir_entry(OVERLAY_DIR, true),
                file_entry(LOOSE_PAGE),
            ]));
            this.copy_browser_source_url(cx);
        });

        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some(file_url(OVERLAY_TOKEN, LOOSE_PAGE))
        );
    }

    #[rstest]
    #[case::server_stopped(false, vec![dir_entry(OVERLAY_DIR, true)])]
    #[case::overlay_root_empty(true, Vec::new())]
    #[case::nothing_hostable(true, vec![dir_entry(PLAIN_DIR, false)])]
    fn none_until_server_hosts_something(
        #[case] running: bool,
        #[case] entries: Vec<OwnedOverlayEntry>,
    ) {
        let mut cx = TestAppContext::single();
        let rt = runtime();
        let view = serverless_console(&mut cx, &rt);

        let url = view.update(&mut cx, |this, _| {
            serve(this, entries);
            this.lifecycle.running = running;
            this.browser_source_url()
        });

        assert_eq!(url, None);
    }

    #[gpui::test]
    fn follows_regenerated_overlay_token(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = serverless_console(cx, &rt);
        view.update(cx, |this, _| {
            serve(this, vec![dir_entry(OVERLAY_DIR, true)])
        });

        cx.update(|cx| {
            crate::server_link_token::publish_link_token(
                forge_types::Secret::new(ROTATED_TOKEN),
                cx,
            )
        });
        cx.run_until_parked();

        let url = view.update(cx, |this, _| this.browser_source_url());
        assert_eq!(url, Some(page_url(ROTATED_TOKEN, OVERLAY_DIR)));
    }

    #[gpui::test]
    fn displayed_url_hides_overlay_token(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = serverless_console(cx, &rt);

        let shown = view.update(cx, |this, _| {
            serve(this, vec![dir_entry(OVERLAY_DIR, true)]);
            this.displayed_browser_source_url()
        });

        let shown = shown.expect("a hosted overlay is offered as a browser source");
        assert!(!shown.contains(OVERLAY_TOKEN), "shown {shown}");
    }

    #[gpui::test]
    fn none_before_overlay_token_known(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = serverless_console(cx, &rt);

        let url = view.update(cx, |this, _| {
            serve(this, vec![dir_entry(OVERLAY_DIR, true)]);
            this.secrets.overlay_token = None;
            this.browser_source_url()
        });

        assert_eq!(url, None);
    }
}

#[rstest]
#[case::running_idle(true, false, true, false)]
#[case::restart_in_flight(true, true, true, true)]
#[case::stopped(false, false, true, true)]
#[case::restart_in_flight_while_stopped(false, true, true, true)]
#[case::running_after_settings_switched_off(true, false, false, false)]
#[case::stopped_and_switched_off(false, false, false, true)]
fn restart_disabled_unless_running_without_restart_in_flight(
    #[case] running: bool,
    #[case] restarting: bool,
    #[case] enabled: bool,
    #[case] disabled: bool,
) {
    let mut cx = TestAppContext::single();
    let rt = runtime();
    let view = serverless_console(&mut cx, &rt);

    let shown = view.update(&mut cx, |this, _| {
        this.lifecycle.running = running;
        this.lifecycle.restarting = restarting;
        this.lifecycle.enabled = enabled;
        this.restart_disabled()
    });

    assert_eq!(shown, disabled);
}

#[rstest]
#[case::running_with_address(true, Some(WILDCARD_BIND), BindState::Bound(WILDCARD_BIND.to_string()))]
#[case::running_before_first_poll(true, None, BindState::AwaitingAddress)]
#[case::stopped(false, None, BindState::Stopped)]
#[case::stopped_with_stale_address(false, Some(WILDCARD_BIND), BindState::Stopped)]
fn bind_field_shows_address_only_while_running(
    #[case] running: bool,
    #[case] bind_address: Option<SocketAddr>,
    #[case] expected: BindState,
) {
    let mut cx = TestAppContext::single();
    let rt = runtime();
    let view = serverless_console(&mut cx, &rt);

    let state = view.update(&mut cx, |this, _| {
        this.lifecycle.running = running;
        this.lifecycle.bind_address = bind_address;
        this.bind_state()
    });

    assert_eq!(state, expected);
}

mod scan_overlay_root {
    use super::*;

    const PAGE: &[u8] = b"<!doctype html>";
    const NOTE: &[u8] = b"notes";

    fn scanned_root() -> OverlayListing {
        let root = tempfile::tempdir().expect("tempdir");
        let hosted = root.path().join("alerts");
        let plain = root.path().join("Assets");
        std::fs::create_dir(&hosted).expect("hosted dir");
        std::fs::create_dir(&plain).expect("plain dir");
        std::fs::create_dir(root.path().join(RESERVED_DIRECTORY)).expect("reserved dir");
        std::fs::write(hosted.join(MARKUP_FILE), PAGE).expect("entry document");
        std::fs::write(hosted.join("alerts.js"), b"").expect("sibling asset");
        std::fs::write(plain.join("style.css"), b"").expect("plain asset");
        std::fs::write(root.path().join("legacy.html"), PAGE).expect("loose page");
        std::fs::write(root.path().join("Notes.txt"), NOTE).expect("loose file");

        runtime().block_on(scan_overlay_root(root.path()))
    }

    #[test]
    fn lists_directories_before_files() {
        let listing = scanned_root();

        let names: Vec<&str> = listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "alerts",
                "Assets",
                RESERVED_DIRECTORY,
                "legacy.html",
                "Notes.txt"
            ]
        );
    }

    #[test]
    fn flags_only_directories_with_entry_document_and_html_files() {
        let listing = scanned_root();

        let kinds: Vec<OwnedOverlayKind> = listing.entries.iter().map(|entry| entry.kind).collect();
        assert_eq!(
            kinds,
            [
                OwnedOverlayKind::Dir { overlay: true },
                OwnedOverlayKind::Dir { overlay: false },
                OwnedOverlayKind::Dir { overlay: false },
                OwnedOverlayKind::File { html: true },
                OwnedOverlayKind::File { html: false },
            ]
        );
    }

    #[test]
    fn reports_child_counts_and_file_sizes() {
        let listing = scanned_root();

        let sizes: Vec<(u32, u64)> = listing
            .entries
            .iter()
            .map(|entry| (entry.child_count, entry.size_bytes))
            .collect();
        assert_eq!(
            sizes,
            [
                (2, 0),
                (1, 0),
                (0, 0),
                (0, PAGE.len() as u64),
                (0, NOTE.len() as u64)
            ]
        );
    }

    #[test]
    fn yields_empty_listing_for_unreadable_root() {
        let root = tempfile::tempdir().expect("tempdir");

        let listing = runtime().block_on(scan_overlay_root(&root.path().join("not-created")));

        assert!(
            listing.entries.is_empty(),
            "a missing overlay root must degrade to an empty picker, not break the poll"
        );
    }
}

mod is_html_path {
    use super::*;

    #[rstest]
    #[case::html("a.html")]
    #[case::htm("a.htm")]
    #[case::upper_html("a.HTML")]
    #[case::mixed_htm("a.Htm")]
    fn accepts(#[case] name: &str) {
        assert!(is_html_path(std::path::Path::new(name)));
    }

    #[rstest]
    #[case::longer_extension("a.htmlx")]
    #[case::text("a.txt")]
    #[case::script("a.js")]
    #[case::bare_name("html")]
    #[case::empty_extension("a.")]
    fn rejects(#[case] name: &str) {
        assert!(!is_html_path(std::path::Path::new(name)));
    }
}

mod clients {
    use super::*;

    #[test]
    fn recent_count_includes_only_clients_inside_window() {
        let clients = [
            snapshot_client("stale", 0.0, RECENT_CLIENT_WINDOW_SECONDS + 1),
            snapshot_client("edge", 0.0, RECENT_CLIENT_WINDOW_SECONDS),
            snapshot_client("fresh", 0.0, 0),
            snapshot_client("skewed", 0.0, -1),
        ];

        assert_eq!(count_recent_clients(&clients), 2);
    }

    #[rstest]
    #[case::silent(0.0, ClientLiveness::Idle)]
    #[case::slow(0.05, ClientLiveness::Active)]
    #[case::fast(12.5, ClientLiveness::Active)]
    fn liveness_follows_event_rate(#[case] eps: f32, #[case] expected: ClientLiveness) {
        let row = client_row_from_snapshot(&snapshot_client("dash", eps, 30));

        assert_eq!(row.liveness, expected);
    }

    #[test]
    fn rows_on_one_remote_ip_get_distinct_keys() {
        let first = client_row_from_snapshot(&snapshot_client("127.0.0.1:51001", 0.0, 30));
        let second = client_row_from_snapshot(&snapshot_client("127.0.0.1:51002", 0.0, 30));

        assert_ne!(
            first.key, second.key,
            "two overlays on one host must not collide on the disconnect button id"
        );
    }

    #[test]
    fn negative_uptime_shows_as_zero() {
        crate::test_support::install_language(forge_storage::Language::En);

        let row = client_row_from_snapshot(&snapshot_client("dash", 0.0, -42));

        assert_eq!(
            row.uptime_short
                .replace(crate::test_support::FORMAT_ISOLATES, ""),
            "0s"
        );
    }
}

#[rstest]
#[case::full_wildcard("*", "*", SUBSCRIBE_ALL_LABEL, SubscriptionChipKind::All)]
#[case::source_and_kind(
    "twitch",
    "chat.message",
    "twitch.chat.message",
    SubscriptionChipKind::Source(EventSource::Twitch)
)]
#[case::twitch_wildcard_kind(
    "twitch",
    "*",
    "twitch.*",
    SubscriptionChipKind::Source(EventSource::Twitch)
)]
#[case::youtube_wildcard_kind(
    "youtube",
    "*",
    "youtube.*",
    SubscriptionChipKind::Source(EventSource::YouTube)
)]
#[case::vtube_source(
    "vtube",
    "model.loaded",
    "vtube.model.loaded",
    SubscriptionChipKind::Source(EventSource::VTube)
)]
#[case::kind_only("*", "chat.message", "chat.message", SubscriptionChipKind::Unknown)]
fn subscription_chip_labels_filter(
    #[case] source: &str,
    #[case] kind: &str,
    #[case] label: &str,
    #[case] chip_kind: SubscriptionChipKind,
) {
    let chip = subscription_chip(&filter(source, kind));

    assert_eq!((chip.label.as_str(), chip.kind), (label, chip_kind));
}

struct HostingConsole {
    view: Entity<ServerConsoleView>,
    root: tempfile::TempDir,
    rt: tokio::runtime::Runtime,
}

fn console_hosting_a_folder(cx: &mut TestAppContext) -> HostingConsole {
    install_language(Language::En);
    install_presentation(cx);
    cx.update(|cx| cx.set_global(forge_components::Toasts::new()));
    let rt = runtime();
    let root = tempfile::tempdir().expect("tempdir");
    let (backend, _writes) = test_backend();
    let server = rt.block_on(stopped_server_hosting(&backend, root.path().to_path_buf()));
    let handle = rt.handle().clone();
    let view = cx.new(|cx| {
        ServerConsoleView::new(
            Some(server),
            handle,
            backend.credentials_repo(),
            backend.settings_repo(),
            cx,
        )
    });
    HostingConsole { view, root, rt }
}

impl HostingConsole {
    fn listed(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.view.read_with(cx, |view, _| {
            view.overlay
                .entries
                .iter()
                .map(|entry| entry.name.clone())
                .collect()
        })
    }

    fn seat_namesake_clients(&self, cx: &mut TestAppContext) -> (ClientId, ClientId) {
        self.view.update(cx, |view, _| {
            view.clients.connected = vec![
                client_row_from_snapshot(&snapshot_client("obs-browser", 0.0, 30)),
                client_row_from_snapshot(&snapshot_client("obs-browser", 0.0, 30)),
            ];
            (view.clients.connected[0].id, view.clients.connected[1].id)
        })
    }

    fn seated_ids(&self, cx: &mut TestAppContext) -> Vec<ClientId> {
        self.view.read_with(cx, |view, _| {
            view.clients.connected.iter().map(|row| row.id).collect()
        })
    }

    fn refresh_until(
        &self,
        cx: &mut TestAppContext,
        mut reached: impl FnMut(&mut TestAppContext) -> bool,
    ) {
        self.view
            .update(cx, |view, cx| view.refresh_overlay_listing(cx));
        pump_until(&self.rt, || {
            cx.run_until_parked();
            reached(cx)
        });
    }
}

mod disconnect {
    use super::*;

    #[gpui::test]
    fn confirming_drops_only_chosen_namesake_row(cx: &mut TestAppContext) {
        let console = console_hosting_a_folder(cx);
        let (first, _second) = console.seat_namesake_clients(cx);

        console.view.update(cx, |view, cx| {
            view.request_disconnect(1, cx);
            view.confirm_disconnect(cx);
        });
        pump_until(&console.rt, || {
            cx.run_until_parked();
            console.seated_ids(cx).len() == 1
        });

        assert_eq!(console.seated_ids(cx), [first]);
    }

    #[gpui::test]
    fn client_server_no_longer_holds_toasts_already_gone(cx: &mut TestAppContext) {
        let console = console_hosting_a_folder(cx);
        console.seat_namesake_clients(cx);

        console.view.update(cx, |view, cx| {
            view.request_disconnect(0, cx);
            view.confirm_disconnect(cx);
        });
        pump_until(&console.rt, || {
            cx.run_until_parked();
            console.seated_ids(cx).len() == 1
        });

        let shown = cx.update(|cx| {
            cx.global::<forge_components::Toasts>()
                .items()
                .iter()
                .map(|toast| (toast.kind, toast.message.to_string()))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            shown,
            [(ToastKind::Info, tr!("server_client_already_gone"))]
        );
    }
}

mod refresh {
    use super::*;

    #[gpui::test]
    fn lists_file_added_to_overlay_folder(cx: &mut TestAppContext) {
        let console = console_hosting_a_folder(cx);
        std::fs::write(console.root.path().join(LOOSE_PAGE), b"<p>").expect("page");

        console.refresh_until(cx, |cx| !console.listed(cx).is_empty());

        assert_eq!(console.listed(cx), [LOOSE_PAGE]);
    }

    #[gpui::test]
    fn drops_pick_that_left_overlay_folder(cx: &mut TestAppContext) {
        let console = console_hosting_a_folder(cx);
        let page = console.root.path().join(LOOSE_PAGE);
        std::fs::write(&page, b"<p>").expect("page");
        console.refresh_until(cx, |cx| console.listed(cx) == [LOOSE_PAGE]);
        console.view.update(cx, |view, cx| {
            view.select_overlay_entry(LOOSE_PAGE.to_owned(), cx)
        });

        std::fs::remove_file(&page).expect("page removed");
        console.refresh_until(cx, |cx| console.listed(cx).is_empty());

        let picked = console
            .view
            .read_with(cx, |view, _| view.overlay.selected.clone());
        assert_eq!(picked, None);
    }
}

mod regenerate {
    use super::*;

    fn bearer(console: &HostingConsole, cx: &mut TestAppContext) -> String {
        console
            .view
            .read_with(cx, |view, _| view.secrets.bearer_token.expose().to_owned())
    }

    fn loaded_bearer(console: &HostingConsole, cx: &mut TestAppContext) -> String {
        pump_until(&console.rt, || {
            cx.run_until_parked();
            !bearer(console, cx).is_empty()
        });
        bearer(console, cx)
    }

    fn confirm_and_wait_for_rotation(
        console: &HostingConsole,
        cx: &mut TestAppContext,
        original: &str,
    ) {
        console.view.update(cx, |view, cx| {
            view.request_regenerate(cx);
            view.confirm_regenerate(cx);
        });
        pump_until(&console.rt, || {
            cx.run_until_parked();
            bearer(console, cx) != original
        });
    }

    #[gpui::test]
    fn cancel_keeps_token(cx: &mut TestAppContext) {
        let console = console_hosting_a_folder(cx);
        let original = loaded_bearer(&console, cx);

        console.view.update(cx, |view, cx| {
            view.request_regenerate(cx);
            view.cancel_regenerate(cx);
        });
        crate::test_support::pump(&console.rt);
        cx.run_until_parked();
        let after_cancel = bearer(&console, cx);
        confirm_and_wait_for_rotation(&console, cx, &original);

        assert_eq!(after_cancel, original);
    }

    #[gpui::test]
    fn confirm_rotates_token(cx: &mut TestAppContext) {
        let console = console_hosting_a_folder(cx);
        let original = loaded_bearer(&console, cx);

        confirm_and_wait_for_rotation(&console, cx, &original);

        assert_ne!(bearer(&console, cx), original);
    }
}

mod poll {
    use super::*;

    fn poll_skipping_serving_facts(
        cx: &mut TestAppContext,
    ) -> (Option<SocketAddr>, Option<SocketAddr>, usize) {
        let rt = runtime();
        let view = serverless_console(cx, &rt);

        view.update(cx, |this, _| {
            serve(this, vec![dir_entry(OVERLAY_DIR, true)]);
            let mut poll = listing_poll(Vec::new());
            poll.bind_address = None;
            poll.overlay = None;
            let resolve = this.apply_poll(poll);
            (
                resolve,
                this.lifecycle.bind_address,
                this.overlay.entries.len(),
            )
        })
    }

    #[gpui::test]
    fn skipped_serving_facts_ask_no_host_resolve(cx: &mut TestAppContext) {
        let (resolve, _, _) = poll_skipping_serving_facts(cx);

        assert_eq!(resolve, None);
    }

    #[gpui::test]
    fn skipped_serving_facts_keep_known_address(cx: &mut TestAppContext) {
        let (_, address, _) = poll_skipping_serving_facts(cx);

        assert_eq!(address, Some(WILDCARD_BIND));
    }

    #[gpui::test]
    fn skipped_serving_facts_keep_listing(cx: &mut TestAppContext) {
        let (_, _, entries) = poll_skipping_serving_facts(cx);

        assert_eq!(entries, 1);
    }

    #[gpui::test]
    fn unreadable_enabled_setting_keeps_shown_state(cx: &mut TestAppContext) {
        install_language(Language::En);
        install_presentation(cx);
        let rt = runtime();
        let (backend, _writes) = test_backend();
        let settings = forge_storage::test_support::MemorySettings::new();
        settings.fail_reads(true);
        let view = cx.new(|cx| {
            ServerConsoleView::new(
                None,
                rt.handle().clone(),
                backend.credentials_repo(),
                Arc::new(settings) as Arc<dyn SettingsRepo>,
                cx,
            )
        });

        let settled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let landed = Arc::clone(&settled);
        view.update(cx, |view, cx| {
            view.lifecycle.enabled = false;
            view.fetch_enabled(cx);
            forge_ui_base::run_async(
                &rt.handle().clone(),
                async {},
                move |_: &mut ServerConsoleView, (), _| {
                    landed.store(true, std::sync::atomic::Ordering::SeqCst);
                },
                cx,
            );
        });
        pump_until(&rt, || {
            cx.run_until_parked();
            settled.load(std::sync::atomic::Ordering::SeqCst)
        });

        assert!(!view.read_with(cx, |view, _| view.lifecycle.enabled));
    }

    #[gpui::test]
    fn new_bind_address_asks_for_host_resolve_once(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = serverless_console(cx, &rt);

        let (first, repeat) = view.update(cx, |this, _| {
            let first = this.apply_poll(listing_poll(Vec::new()));
            this.lifecycle.routable_host_resolved_for.clone_from(&first);
            (first, this.apply_poll(listing_poll(Vec::new())))
        });

        assert_eq!((first, repeat), (Some(WILDCARD_BIND), None));
    }
}
