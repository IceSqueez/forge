use forge_types::{RecoverMutex, UserText, VerbatimText};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use time::OffsetDateTime;

use forge_platform_core::RowSpacing;
use forge_platform_core::{
    BuiltinContent, ContentList, ContentListItem, DetailSection, SectionIcon, Tone, TrailingToken,
};

use crate::client::DiscordClient;
use crate::vocabulary::labels;
use crate::webhook_registry::WebhookRegistry;

pub(crate) const RECENT_POSTS_CAP: usize = 20;

#[derive(Debug, Clone)]
pub(crate) struct SendRecord {
    webhook_name: String,
    message_id: Option<String>,
    had_embed: bool,
    ok: bool,
    sent_at: OffsetDateTime,
}

#[derive(Default)]
pub(crate) struct DiscordContentSnapshot {
    pub(crate) registry: WebhookRegistry,
    recent_posts: VecDeque<SendRecord>,
}

pub(crate) fn make_content_state() -> Arc<Mutex<DiscordContentSnapshot>> {
    Arc::new(Mutex::new(DiscordContentSnapshot::default()))
}

#[derive(Debug, Clone)]
pub struct WebhookPost {
    pub webhook_name: String,
    pub had_embed: bool,
    pub ok: bool,
    pub sent_at: OffsetDateTime,
}

impl DiscordClient {
    pub(crate) fn webhook_names(&self) -> Vec<String> {
        let snap = self.content_state().lock_recover();
        snap.registry.names().to_vec()
    }

    pub fn recent_posts(&self) -> Vec<WebhookPost> {
        let snap = self.content_state().lock_recover();
        snap.recent_posts
            .iter()
            .map(|record| WebhookPost {
                webhook_name: record.webhook_name.clone(),
                had_embed: record.had_embed,
                ok: record.ok,
                sent_at: record.sent_at,
            })
            .collect()
    }
}

pub(crate) fn record_send(
    snap: &mut DiscordContentSnapshot,
    webhook_name: &str,
    message_id: Option<String>,
    had_embed: bool,
    ok: bool,
) {
    snap.registry.record_outcome(webhook_name, ok);
    snap.recent_posts.push_front(SendRecord {
        webhook_name: webhook_name.to_owned(),
        message_id,
        had_embed,
        ok,
        sent_at: OffsetDateTime::now_utc(),
    });
    if snap.recent_posts.len() > RECENT_POSTS_CAP {
        snap.recent_posts.pop_back();
    }
}

impl BuiltinContent for DiscordClient {
    fn sections(&self) -> Vec<DetailSection> {
        let snap = self.content_state().lock_recover();

        let webhook_items: Vec<ContentListItem> = snap
            .registry
            .names()
            .iter()
            .map(|name| {
                let last_ok = snap.registry.last_ok(name);
                let succeeded = last_ok == Some(true);
                let badge = match last_ok {
                    Some(true) => TrailingToken::Badge(labels::READY.into(), Tone::Positive),
                    Some(false) => TrailingToken::Badge(labels::ERROR.into(), Tone::Critical),
                    None => TrailingToken::Badge(labels::NEVER_SENT.into(), Tone::Muted),
                };
                ContentListItem {
                    icon: SectionIcon::new("webhook"),
                    icon_tint: None,
                    name: name.clone(),
                    name_is_identifier: true,
                    active: succeeded,
                    active_label: succeeded.then(|| labels::OK.into()),
                    trailing: vec![badge],
                    enabled: true,
                    on_click: None,
                }
            })
            .collect();

        let post_items: Vec<ContentListItem> = snap
            .recent_posts
            .iter()
            .map(|r| {
                let short_id = r
                    .message_id
                    .as_deref()
                    .map(|id| id.chars().take(8).collect::<String>())
                    .unwrap_or_else(|| "no-id".to_owned());
                let ts = format!(
                    "{:02}:{:02}:{:02}",
                    r.sent_at.hour(),
                    r.sent_at.minute(),
                    r.sent_at.second()
                );
                ContentListItem {
                    icon: SectionIcon::new("message"),
                    icon_tint: None,
                    name: format!("{}: {short_id}", r.webhook_name),
                    name_is_identifier: true,
                    active: r.ok,
                    active_label: if r.had_embed {
                        Some(labels::EMBED.into())
                    } else {
                        None
                    },
                    trailing: vec![TrailingToken::Label(VerbatimText::new(ts).into())],
                    enabled: true,
                    on_click: None,
                }
            })
            .collect();

        let webhook_count: UserText = VerbatimText::new(webhook_items.len().to_string()).into();
        let post_count: UserText = VerbatimText::new(post_items.len().to_string()).into();

        vec![DetailSection::TwoColumnLists {
            left: Box::new(ContentList {
                title: labels::CHANNEL_BINDINGS.into(),
                icon: SectionIcon::new("webhook"),
                icon_tint: None,
                inline_label: None,
                count_label: Some(webhook_count),
                visible_rows: None,
                row_spacing: RowSpacing::Standard,
                refreshable: false,
                items: webhook_items.into(),
            }),
            right: Box::new(ContentList {
                title: labels::RECENT_POSTS.into(),
                icon: SectionIcon::new("message"),
                icon_tint: None,
                inline_label: None,
                count_label: Some(post_count),
                visible_rows: None,
                row_spacing: RowSpacing::Standard,
                refreshable: false,
                items: post_items.into(),
            }),
        }]
    }

    fn content_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::DiscordClient;

    fn client() -> Arc<DiscordClient> {
        DiscordClient::new_for_test(Arc::new(
            forge_storage::test_support::MemoryCredentials::default(),
        ))
    }

    mod recent_posts {
        use super::*;

        #[test]
        fn are_newest_first() {
            let client = client();
            {
                let mut snap = client.content_state().lock().unwrap();
                record_send(&mut snap, "oldest", None, false, true);
                record_send(&mut snap, "middle", None, true, true);
                record_send(&mut snap, "newest", None, false, false);
            }

            let names: Vec<String> = client
                .recent_posts()
                .into_iter()
                .map(|post| post.webhook_name)
                .collect();

            assert_eq!(names, ["newest", "middle", "oldest"]);
        }

        #[test]
        fn carry_embed_flag_with_outcome() {
            let client = client();
            {
                let mut snap = client.content_state().lock().unwrap();
                record_send(&mut snap, "alerts", None, true, false);
            }

            let post = client.recent_posts().remove(0);

            assert_eq!((post.had_embed, post.ok), (true, false));
        }

        #[test]
        fn evict_oldest_at_capacity() {
            let snap_arc = make_content_state();
            let mut snap = snap_arc.lock().unwrap();
            for i in 0..RECENT_POSTS_CAP + 1 {
                record_send(&mut snap, &format!("send-{i}"), None, false, true);
            }

            assert_eq!(snap.recent_posts.len(), RECENT_POSTS_CAP);
            assert_eq!(snap.recent_posts.front().unwrap().webhook_name, "send-20");
            assert_eq!(snap.recent_posts.back().unwrap().webhook_name, "send-1");
        }
    }

    mod record_send {
        use super::*;

        #[test]
        fn keeps_message_id_of_send() {
            let snap_arc = make_content_state();
            let mut snap = snap_arc.lock().unwrap();

            record_send(&mut snap, "alerts", Some("msg123".to_owned()), false, true);

            let post = &snap.recent_posts[0];
            assert_eq!(
                (
                    post.webhook_name.as_str(),
                    post.message_id.as_deref(),
                    post.ok
                ),
                ("alerts", Some("msg123"), true)
            );
        }

        #[test]
        fn leaves_registry_unchanged() {
            let snap_arc = make_content_state();
            let mut snap = snap_arc.lock().unwrap();

            record_send(&mut snap, "alerts", Some("msg123".to_owned()), false, true);

            assert!(snap.registry.is_empty());
        }

        #[test]
        fn last_ok_reflects_latest_send() {
            let snap_arc = make_content_state();
            let mut snap = snap_arc.lock().unwrap();
            record_send(&mut snap, "alerts", None, false, true);
            record_send(&mut snap, "alerts", None, false, false);

            assert_eq!(snap.registry.last_ok("alerts"), Some(false));
        }
    }

    mod binding_row {
        use rstest::rstest;

        use super::*;

        const BINDING: &str = "alerts";

        fn binding_badge(last_send_ok: Option<bool>) -> (bool, Vec<TrailingToken>) {
            let client = client();
            {
                let mut snap = client.content_state().lock().unwrap();
                snap.registry.insert(BINDING);
                if let Some(ok) = last_send_ok {
                    record_send(&mut snap, BINDING, None, false, ok);
                }
            }
            let sections = client.sections();
            let Some(DetailSection::TwoColumnLists { left, .. }) = sections.first() else {
                panic!("discord content leads with the two binding/post lists");
            };
            let row = left.items.first().expect("the stored binding is listed");
            (row.active, row.trailing.clone())
        }

        #[rstest]
        #[case::never_sent(None, false, labels::NEVER_SENT, Tone::Muted)]
        #[case::last_send_succeeded(Some(true), true, labels::READY, Tone::Positive)]
        #[case::last_send_failed(Some(false), false, labels::ERROR, Tone::Critical)]
        fn badge_reflects_last_send_outcome(
            #[case] last_send_ok: Option<bool>,
            #[case] active: bool,
            #[case] label: forge_types::MessageCode,
            #[case] tone: Tone,
        ) {
            assert_eq!(
                binding_badge(last_send_ok),
                (active, vec![TrailingToken::Badge(label.into(), tone)])
            );
        }
    }
}
