use forge_components::{
    ForgePalette, GlyphArt, GridPickerGroup, GridPickerItem, GridPickerItemState, GridScope,
    GridSection, Icon, tr,
};
use forge_registry::{TriggerCategory, TriggerKindDescriptor, TriggerRegistry};
use gpui::SharedString;
use std::collections::HashMap;

use crate::form_kit::kind_copy::{trigger_name, trigger_summary};
use crate::form_kit::trigger_platform::TriggerPlatform;

pub(crate) fn build_kind_groups(
    registry: &TriggerRegistry,
    palette: &ForgePalette,
) -> (Vec<GridPickerGroup>, HashMap<SharedString, String>) {
    let kinds: Vec<PickableKind<'_>> = registry
        .all()
        .map(|descriptor| PickableKind {
            platform: TriggerPlatform::from_kind_id(descriptor.id(), registry),
            subgroup: subgroup_of(descriptor.category()),
            name: trigger_name(descriptor),
            descriptor,
        })
        .collect();

    let mut groups: Vec<GridPickerGroup> = Vec::new();
    let mut picks: HashMap<SharedString, String> = HashMap::new();
    let sections = TriggerPlatform::ordered()
        .into_iter()
        .map(Some)
        .chain([None]);

    for platform in sections {
        let section = section_of(platform.as_ref(), palette);
        for category in CATEGORY_ORDER {
            let mut members: Vec<&PickableKind<'_>> = kinds
                .iter()
                .filter(|kind| kind.platform == platform && kind.subgroup == category)
                .collect();
            if members.is_empty() {
                continue;
            }
            members.sort_by(|a, b| {
                a.name
                    .cmp(&b.name)
                    .then_with(|| a.descriptor.id().cmp(b.descriptor.id()))
            });

            let mut items = Vec::with_capacity(members.len());
            for kind in members {
                let id = SharedString::from(format!("kind-{}", kind.descriptor.id()));
                picks.insert(id.clone(), kind.descriptor.id().to_owned());
                items.push(GridPickerItem {
                    id,
                    glyph: GlyphArt::Icon(Icon::from_name(kind.descriptor.icon_name())),
                    tint: section.dot_color,
                    name: kind.name.clone().into(),
                    desc: trigger_summary(kind.descriptor).into(),
                    state: GridPickerItemState::Normal,
                    keywords: kind.descriptor.search_text().to_owned().into(),
                    matches: None,
                });
            }
            groups.push(GridPickerGroup {
                label: category_label(category),
                dot_color: section.dot_color,
                scope: GridScope::Section(section.clone()),
                items,
            });
        }
    }

    (groups, picks)
}

struct PickableKind<'a> {
    platform: Option<TriggerPlatform>,
    subgroup: TriggerCategory,
    name: String,
    descriptor: &'a dyn TriggerKindDescriptor,
}

const OTHER_SECTION: &str = "other";

fn section_of(platform: Option<&TriggerPlatform>, palette: &ForgePalette) -> GridSection {
    match platform {
        Some(platform) => GridSection {
            key: platform.element_key().into(),
            label: platform.display().into(),
            dot_color: platform.dot(palette),
        },
        None => GridSection {
            key: OTHER_SECTION.into(),
            label: tr!("trigger_cat_other").into(),
            dot_color: palette.text_muted,
        },
    }
}

fn subgroup_of(category: TriggerCategory) -> TriggerCategory {
    match category {
        TriggerCategory::Integration => TriggerCategory::Ungrouped,
        other => other,
    }
}

const CATEGORY_ORDER: [TriggerCategory; 20] = [
    TriggerCategory::Chat,
    TriggerCategory::Subscriptions,
    TriggerCategory::Bits,
    TriggerCategory::Raids,
    TriggerCategory::ChannelPoints,
    TriggerCategory::Polls,
    TriggerCategory::Predictions,
    TriggerCategory::Hype,
    TriggerCategory::Charity,
    TriggerCategory::Donations,
    TriggerCategory::Goals,
    TriggerCategory::Clips,
    TriggerCategory::Streams,
    TriggerCategory::Users,
    TriggerCategory::Moderation,
    TriggerCategory::Integration,
    TriggerCategory::Timer,
    TriggerCategory::Server,
    TriggerCategory::Core,
    TriggerCategory::Ungrouped,
];

fn category_label(category: TriggerCategory) -> SharedString {
    match category {
        TriggerCategory::Chat => tr!("trigger_cat_chat"),
        TriggerCategory::Subscriptions => tr!("trigger_cat_subscriptions"),
        TriggerCategory::Bits => tr!("trigger_cat_bits"),
        TriggerCategory::Raids => tr!("trigger_cat_raids"),
        TriggerCategory::Moderation => tr!("trigger_cat_moderation"),
        TriggerCategory::ChannelPoints => tr!("trigger_cat_channel_points"),
        TriggerCategory::Polls => tr!("trigger_cat_polls"),
        TriggerCategory::Predictions => tr!("trigger_cat_predictions"),
        TriggerCategory::Hype => tr!("trigger_cat_hype"),
        TriggerCategory::Charity => tr!("trigger_cat_charity"),
        TriggerCategory::Donations => tr!("trigger_cat_donations"),
        TriggerCategory::Goals => tr!("trigger_cat_goals"),
        TriggerCategory::Clips => tr!("trigger_cat_clips"),
        TriggerCategory::Streams => tr!("trigger_cat_streams"),
        TriggerCategory::Users => tr!("trigger_cat_users"),
        TriggerCategory::Core => tr!("trigger_cat_core"),
        TriggerCategory::Server => tr!("triggers_create_cat_server"),
        TriggerCategory::Timer => tr!("triggers_create_cat_timer"),
        TriggerCategory::Ungrouped | TriggerCategory::Integration => tr!("trigger_cat_other"),
    }
    .into()
}
