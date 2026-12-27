use forge_events::{Event, EventSeverity, EventSource};
use forge_platform_core::HealthDelta;
use serde_json::json;

use crate::catalog::ObsCatalog;
use crate::health::{
    CPU_FPS_METRIC, DROPPED_METRIC, FrameCounterSample, HealthSnapshot, RECORDING_METRIC,
    STREAM_METRIC, StreamByteSample,
};
use crate::item_ids::SceneItemIds;
use crate::source::SourceInfo;
use crate::vocabulary::event_kinds;
use crate::vocabulary::fields::{
    audio as audio_fields, collection as collection_fields, connection as connection_fields,
    filter as filter_fields, profile as profile_fields, recording as recording_fields,
    scene as scene_fields, source as source_fields, streaming as streaming_fields,
    transition as transition_fields, virtualcam as virtualcam_fields,
};

pub(crate) fn make_connection_connected() -> Event {
    Event::new(
        EventSource::Obs,
        event_kinds::CONNECTION_CONNECTED,
        json!({}),
    )
}

pub(crate) fn make_connection_disconnected(reason: &str, detail: Option<&str>) -> Event {
    Event::new(
        EventSource::Obs,
        event_kinds::CONNECTION_DISCONNECTED,
        json!({
            (connection_fields::REASON): reason,
            (connection_fields::DETAIL): detail,
        }),
    )
}

pub(crate) fn make_connection_auth_failed(message: &str) -> Event {
    let mut event = Event::new(
        EventSource::Obs,
        event_kinds::CONNECTION_AUTH_FAILED,
        json!({ (connection_fields::ERROR_MESSAGE): message }),
    );
    event.severity = EventSeverity::Failure;
    event
}

pub(crate) fn make_scene_changed_event(from_scene: Option<&str>, to_scene: &str) -> Event {
    let payload = json!({
        (scene_fields::FROM_SCENE): from_scene.unwrap_or(""),
        (scene_fields::TO_SCENE): to_scene,
    });
    let mut event = Event::new(EventSource::Obs, event_kinds::SCENE_CHANGED, payload);
    event.severity = EventSeverity::Positive;
    event
}

pub(crate) fn make_record_event(active: bool, path: Option<&str>) -> Event {
    let kind = if active {
        event_kinds::RECORDING_STARTED
    } else {
        event_kinds::RECORDING_STOPPED
    };
    Event::new(
        EventSource::Obs,
        kind,
        json!({ (recording_fields::OUTPUT_PATH): path }),
    )
}

pub(crate) fn make_record_state_event(
    active: bool,
    state: &obws::events::OutputState,
    path: Option<&str>,
) -> Event {
    use obws::events::OutputState;
    let kind = match state {
        OutputState::Starting => event_kinds::RECORDING_STARTING,
        OutputState::Stopping => event_kinds::RECORDING_STOPPING,
        OutputState::Paused => event_kinds::RECORDING_PAUSED,
        OutputState::Resumed => event_kinds::RECORDING_RESUMED,
        _ => {
            if active {
                event_kinds::RECORDING_STARTED
            } else {
                event_kinds::RECORDING_STOPPED
            }
        }
    };
    Event::new(
        EventSource::Obs,
        kind,
        json!({
            (recording_fields::IS_ACTIVE): active,
            (recording_fields::OUTPUT_PATH): path,
        }),
    )
}

pub(crate) fn make_virtualcam_event(active: bool, state: &obws::events::OutputState) -> Event {
    use obws::events::OutputState;
    let kind = match state {
        OutputState::Starting => event_kinds::VIRTUALCAM_STARTING,
        OutputState::Started => event_kinds::VIRTUALCAM_STARTED,
        OutputState::Stopping => event_kinds::VIRTUALCAM_STOPPING,
        OutputState::Stopped => event_kinds::VIRTUALCAM_STOPPED,
        _ => {
            if active {
                event_kinds::VIRTUALCAM_STARTED
            } else {
                event_kinds::VIRTUALCAM_STOPPED
            }
        }
    };
    Event::new(
        EventSource::Obs,
        kind,
        json!({ (virtualcam_fields::IS_ACTIVE): active }),
    )
}

pub(crate) fn make_stream_event(active: bool, state: &obws::events::OutputState) -> Event {
    use obws::events::OutputState;
    let kind = match state {
        OutputState::Starting => event_kinds::STREAMING_STARTING,
        OutputState::Started => event_kinds::STREAMING_STARTED,
        OutputState::Stopping => event_kinds::STREAMING_STOPPING,
        OutputState::Stopped => event_kinds::STREAMING_STOPPED,
        OutputState::Reconnecting => event_kinds::STREAMING_RECONNECTING,
        OutputState::Reconnected => event_kinds::STREAMING_RECONNECTED,
        _ => {
            if active {
                event_kinds::STREAMING_STARTED
            } else {
                event_kinds::STREAMING_STOPPED
            }
        }
    };
    Event::new(
        EventSource::Obs,
        kind,
        json!({ (streaming_fields::IS_ACTIVE): active }),
    )
}

pub(crate) fn map_obs_event(ev: &obws::events::Event, from_scene: Option<&str>) -> Option<Event> {
    match ev {
        obws::events::Event::CurrentProgramSceneChanged { id } => {
            Some(make_scene_changed_event(from_scene, &id.name))
        }
        obws::events::Event::CurrentPreviewSceneChanged { id } => Some(Event::new(
            EventSource::Obs,
            event_kinds::SCENE_PREVIEW_CHANGED,
            json!({
                (scene_fields::SCENE_NAME_OLD): from_scene.unwrap_or(""),
                (scene_fields::SCENE_NAME_NEW): id.name,
            }),
        )),
        obws::events::Event::SceneListChanged { scenes } => {
            let names: Vec<&str> = scenes.iter().map(|s| s.name.as_str()).collect();
            Some(Event::new(
                EventSource::Obs,
                event_kinds::SCENE_LIST_CHANGED,
                json!({ (scene_fields::ALL_NAMES): names }),
            ))
        }
        obws::events::Event::SceneCreated { id, .. } => Some(Event::new(
            EventSource::Obs,
            event_kinds::SCENE_CREATED,
            json!({ (scene_fields::SCENE_NAME): id.name }),
        )),
        obws::events::Event::SceneRemoved { id, .. } => Some(Event::new(
            EventSource::Obs,
            event_kinds::SCENE_REMOVED,
            json!({ (scene_fields::SCENE_NAME): id.name }),
        )),
        obws::events::Event::SceneNameChanged {
            old_name, new_name, ..
        } => Some(Event::new(
            EventSource::Obs,
            event_kinds::SCENE_RENAMED,
            json!({
                (scene_fields::SCENE_NAME_OLD): old_name,
                (scene_fields::SCENE_NAME_NEW): new_name,
            }),
        )),
        obws::events::Event::CurrentProfileChanged { name } => Some(Event::new(
            EventSource::Obs,
            event_kinds::PROFILE_CURRENT_CHANGED,
            json!({ (profile_fields::PROFILE_NAME): name }),
        )),
        obws::events::Event::ProfileListChanged { profiles } => Some(Event::new(
            EventSource::Obs,
            event_kinds::PROFILE_LIST_CHANGED,
            json!({ (profile_fields::ALL_NAMES): profiles }),
        )),
        obws::events::Event::SceneCollectionListChanged { collections } => Some(Event::new(
            EventSource::Obs,
            event_kinds::COLLECTION_LIST_CHANGED,
            json!({ (collection_fields::ALL_NAMES): collections }),
        )),
        obws::events::Event::CurrentSceneCollectionChanging { name } => Some(Event::new(
            EventSource::Obs,
            event_kinds::COLLECTION_CHANGING,
            json!({ (collection_fields::COLLECTION_NAME): name }),
        )),
        obws::events::Event::CurrentSceneCollectionChanged { name } => Some(Event::new(
            EventSource::Obs,
            event_kinds::COLLECTION_CHANGED,
            json!({ (collection_fields::COLLECTION_NAME): name }),
        )),
        obws::events::Event::RecordStateChanged {
            active,
            state,
            path,
        } => {
            use obws::events::OutputState;
            match state {
                OutputState::Started | OutputState::Stopped => {
                    Some(make_record_event(*active, path.as_deref()))
                }
                _ => Some(make_record_state_event(*active, state, path.as_deref())),
            }
        }
        obws::events::Event::RecordFileChanged { path } => Some(Event::new(
            EventSource::Obs,
            event_kinds::RECORDING_FILE_CHANGED,
            json!({ (recording_fields::OUTPUT_PATH): path }),
        )),
        obws::events::Event::StreamStateChanged { active, state } => {
            Some(make_stream_event(*active, state))
        }
        obws::events::Event::VirtualcamStateChanged { active, state } => {
            Some(make_virtualcam_event(*active, state))
        }
        obws::events::Event::StudioModeStateChanged { enabled } => {
            let kind = if *enabled {
                event_kinds::STUDIO_ENABLED
            } else {
                event_kinds::STUDIO_DISABLED
            };
            Some(Event::new(EventSource::Obs, kind, json!({})))
        }
        obws::events::Event::SceneTransitionStarted { id } => Some(Event::new(
            EventSource::Obs,
            event_kinds::TRANSITION_STARTED,
            json!({ (transition_fields::TRANSITION_NAME): id.name }),
        )),
        obws::events::Event::SceneTransitionEnded { id } => Some(Event::new(
            EventSource::Obs,
            event_kinds::TRANSITION_ENDED,
            json!({ (transition_fields::TRANSITION_NAME): id.name }),
        )),
        obws::events::Event::SceneTransitionVideoEnded { id } => Some(Event::new(
            EventSource::Obs,
            event_kinds::TRANSITION_VIDEO_ENDED,
            json!({ (transition_fields::TRANSITION_NAME): id.name }),
        )),
        obws::events::Event::InputMuteStateChanged { id, muted } => Some(Event::new(
            EventSource::Obs,
            event_kinds::AUDIO_SOURCE_MUTE_CHANGED,
            json!({ (audio_fields::SOURCE_NAME): id.name, (audio_fields::IS_MUTED): muted }),
        )),
        obws::events::Event::InputVolumeChanged { id, mul, db } => Some(Event::new(
            EventSource::Obs,
            event_kinds::AUDIO_SOURCE_VOLUME_CHANGED,
            json!({
                (audio_fields::SOURCE_NAME): id.name,
                (audio_fields::VOLUME_DB): db,
                (audio_fields::VOLUME_MULTIPLIER): mul,
            }),
        )),
        obws::events::Event::InputAudioBalanceChanged { id, audio_balance } => Some(Event::new(
            EventSource::Obs,
            event_kinds::AUDIO_SOURCE_BALANCE_CHANGED,
            json!({ (audio_fields::SOURCE_NAME): id.name, (audio_fields::BALANCE): audio_balance }),
        )),
        obws::events::Event::InputAudioSyncOffsetChanged { id, offset } => Some(Event::new(
            EventSource::Obs,
            event_kinds::AUDIO_SOURCE_SYNC_OFFSET_CHANGED,
            json!({
                (audio_fields::SOURCE_NAME): id.name,
                (audio_fields::SYNC_OFFSET_MS): offset.whole_milliseconds(),
            }),
        )),
        obws::events::Event::SceneItemCreated {
            scene,
            source,
            item_id,
            ..
        } => Some(Event::new(
            EventSource::Obs,
            event_kinds::SOURCE_SCENE_ITEM_CREATED,
            json!({
                (source_fields::SCENE_NAME): scene.name,
                (source_fields::SOURCE_NAME): source.name,
                (source_fields::ITEM_ID): item_id,
            }),
        )),
        obws::events::Event::SceneItemRemoved {
            scene,
            source,
            item_id,
        } => Some(Event::new(
            EventSource::Obs,
            event_kinds::SOURCE_SCENE_ITEM_REMOVED,
            json!({
                (source_fields::SCENE_NAME): scene.name,
                (source_fields::SOURCE_NAME): source.name,
                (source_fields::ITEM_ID): item_id,
            }),
        )),
        obws::events::Event::InputCreated {
            id,
            unversioned_kind,
            ..
        } => Some(Event::new(
            EventSource::Obs,
            event_kinds::SOURCE_INPUT_CREATED,
            json!({
                (source_fields::SOURCE_NAME): id.name,
                (source_fields::SOURCE_KIND): unversioned_kind,
            }),
        )),
        obws::events::Event::InputRemoved { id } => Some(Event::new(
            EventSource::Obs,
            event_kinds::SOURCE_INPUT_REMOVED,
            json!({ (source_fields::SOURCE_NAME): id.name }),
        )),
        obws::events::Event::InputNameChanged {
            old_name, new_name, ..
        } => Some(Event::new(
            EventSource::Obs,
            event_kinds::SOURCE_INPUT_RENAMED,
            json!({
                (source_fields::SOURCE_NAME_OLD): old_name,
                (source_fields::SOURCE_NAME_NEW): new_name,
            }),
        )),
        obws::events::Event::SourceFilterCreated {
            source,
            filter,
            kind,
            ..
        } => Some(Event::new(
            EventSource::Obs,
            event_kinds::FILTER_CREATED,
            json!({
                (filter_fields::SOURCE_NAME): source,
                (filter_fields::FILTER_NAME): filter,
                (filter_fields::FILTER_KIND): kind,
            }),
        )),
        obws::events::Event::SourceFilterRemoved { source, filter } => Some(Event::new(
            EventSource::Obs,
            event_kinds::FILTER_REMOVED,
            json!({
                (filter_fields::SOURCE_NAME): source,
                (filter_fields::FILTER_NAME): filter,
            }),
        )),
        obws::events::Event::SourceFilterEnableStateChanged {
            source,
            filter,
            enabled,
        } => Some(Event::new(
            EventSource::Obs,
            event_kinds::FILTER_ENABLED_CHANGED,
            json!({
                (filter_fields::SOURCE_NAME): source,
                (filter_fields::FILTER_NAME): filter,
                (filter_fields::IS_ENABLED): enabled,
            }),
        )),
        _ => None,
    }
}

pub(crate) fn map_scene_item_visibility(scene: &str, source: &str, enabled: bool) -> Event {
    Event::new(
        EventSource::Obs,
        event_kinds::SOURCE_VISIBILITY_CHANGED,
        json!({
            (source_fields::SCENE_NAME): scene,
            (source_fields::SOURCE_NAME): source,
            (source_fields::IS_VISIBLE): enabled,
        }),
    )
}

pub(crate) fn map_scene_item_lock(scene: &str, source: &str, locked: bool) -> Event {
    Event::new(
        EventSource::Obs,
        event_kinds::SOURCE_LOCK_CHANGED,
        json!({
            (source_fields::SCENE_NAME): scene,
            (source_fields::SOURCE_NAME): source,
            (source_fields::IS_LOCKED): locked,
        }),
    )
}

pub(crate) fn apply_item_id_update(ev: &obws::events::Event, ids: &mut SceneItemIds) {
    match ev {
        obws::events::Event::SceneItemCreated {
            scene,
            source,
            item_id,
            ..
        } => {
            if let Ok(item_id) = i64::try_from(*item_id) {
                ids.insert(&scene.name, item_id, &source.name);
            }
        }
        obws::events::Event::SceneItemRemoved { scene, item_id, .. } => {
            if let Ok(item_id) = i64::try_from(*item_id) {
                ids.remove_item(&scene.name, item_id);
            }
        }
        obws::events::Event::SceneRemoved { id, .. } => ids.remove_scene(&id.name),
        obws::events::Event::SceneNameChanged {
            old_name, new_name, ..
        } => ids.rename_scene(old_name, new_name),
        obws::events::Event::InputRemoved { id } => ids.remove_source(&id.name),
        obws::events::Event::InputNameChanged {
            old_name, new_name, ..
        } => ids.rename_source(old_name, new_name),
        obws::events::Event::CurrentSceneCollectionChanging { .. }
        | obws::events::Event::CurrentSceneCollectionChanged { .. } => ids.clear(),
        _ => {}
    }
}

pub(crate) fn apply_catalog_update(ev: &obws::events::Event, catalog: &mut ObsCatalog) -> bool {
    match ev {
        obws::events::Event::CurrentProgramSceneChanged { id } => {
            catalog.current_scene = Some(id.name.clone());
        }
        obws::events::Event::CurrentPreviewSceneChanged { id } => {
            catalog.current_preview_scene = Some(id.name.clone());
        }
        obws::events::Event::SceneListChanged { scenes } => {
            catalog.scenes = scenes.iter().map(|s| s.name.clone()).collect();
        }
        obws::events::Event::SceneCreated { id, .. } => {
            if !catalog.scenes.contains(&id.name) {
                catalog.scenes.push(id.name.clone());
            }
        }
        obws::events::Event::SceneRemoved { id, .. } => {
            catalog.scenes.retain(|s| s != &id.name);
            catalog.sources.remove(id.name.as_str());
            if catalog.current_scene.as_deref() == Some(id.name.as_str()) {
                catalog.current_scene = None;
            }
            if catalog.current_preview_scene.as_deref() == Some(id.name.as_str()) {
                catalog.current_preview_scene = None;
            }
        }
        obws::events::Event::SceneNameChanged {
            old_name, new_name, ..
        } => {
            for scene in &mut catalog.scenes {
                if scene == old_name {
                    scene.clone_from(new_name);
                }
            }
            if catalog.current_scene.as_deref() == Some(old_name.as_str()) {
                catalog.current_scene = Some(new_name.clone());
            }
            if catalog.current_preview_scene.as_deref() == Some(old_name.as_str()) {
                catalog.current_preview_scene = Some(new_name.clone());
            }
            if let Some(sources) = catalog.sources.remove(old_name.as_str()) {
                catalog.sources.insert(new_name.clone(), sources);
            }
        }
        obws::events::Event::SceneItemCreated { scene, source, .. } => {
            let items = catalog.sources.entry(scene.name.clone()).or_default();
            if !items.iter().any(|s| s.name == source.name) {
                items.push(SourceInfo {
                    name: source.name.clone(),
                    visible: true,
                    locked: false,
                    audio_db: None,
                    kind: None,
                });
            }
        }
        obws::events::Event::SceneItemRemoved { scene, source, .. } => {
            if let Some(items) = catalog.sources.get_mut(&scene.name) {
                items.retain(|s| s.name != source.name);
            }
        }
        obws::events::Event::InputCreated {
            id,
            unversioned_kind,
            ..
        } => {
            if crate::catalog::is_audio_kind(Some(unversioned_kind))
                && !catalog.audio_inputs.iter().any(|n| n == &id.name)
            {
                catalog.audio_inputs.push(id.name.clone());
            }
        }
        obws::events::Event::InputRemoved { id } => {
            catalog.audio_inputs.retain(|n| n != &id.name);
            for items in catalog.sources.values_mut() {
                items.retain(|s| s.name != id.name);
            }
        }
        obws::events::Event::InputNameChanged {
            old_name, new_name, ..
        } => {
            for name in &mut catalog.audio_inputs {
                if name == old_name {
                    name.clone_from(new_name);
                }
            }
            for items in catalog.sources.values_mut() {
                for item in items.iter_mut() {
                    if &item.name == old_name {
                        item.name.clone_from(new_name);
                    }
                }
            }
        }
        obws::events::Event::InputVolumeChanged { id, db, .. } => {
            for items in catalog.sources.values_mut() {
                for item in items.iter_mut() {
                    if item.name == id.name {
                        item.audio_db = Some(*db as f32);
                    }
                }
            }
        }
        obws::events::Event::StudioModeStateChanged { enabled: false } => {
            catalog.current_preview_scene = None;
        }
        obws::events::Event::CurrentSceneCollectionChanging { .. }
        | obws::events::Event::CurrentSceneCollectionChanged { .. } => {}
        _ => return false,
    }
    catalog.revision = catalog.revision.wrapping_add(1);
    true
}

pub(crate) fn apply_health_update(
    ev: &obws::events::Event,
    snapshot: &mut HealthSnapshot,
) -> Vec<HealthDelta> {
    match ev {
        obws::events::Event::StreamStateChanged { active, .. } => {
            if snapshot.stream_active == *active {
                return vec![];
            }
            snapshot.stream_active = *active;
            vec![crate::health::delta(STREAM_METRIC, snapshot)]
        }
        obws::events::Event::RecordStateChanged { active, state, .. } => {
            let paused = *state == obws::events::OutputState::Paused;
            if snapshot.record_active == *active && snapshot.record_paused == paused {
                return vec![];
            }
            snapshot.record_active = *active;
            snapshot.record_paused = paused;
            vec![crate::health::delta(RECORDING_METRIC, snapshot)]
        }
        _ => vec![],
    }
}

const OBS_FRAME_LAG_WARNING_PCT: f64 = 1.0;
const FRAME_LAG_PCT_BASE: f64 = 100.0;

fn frame_lag_detected(
    prev_sample: &mut Option<FrameCounterSample>,
    current: FrameCounterSample,
) -> bool {
    let lagging = match *prev_sample {
        Some(prev) if current.total >= prev.total && current.skipped >= prev.skipped => {
            let total_delta = current.total - prev.total;
            let skipped_delta = current.skipped - prev.skipped;
            total_delta > 0
                && (f64::from(skipped_delta) / f64::from(total_delta)) * FRAME_LAG_PCT_BASE
                    > OBS_FRAME_LAG_WARNING_PCT
        }
        _ => false,
    };
    *prev_sample = Some(current);
    lagging
}

pub(crate) fn apply_stats_update(
    stats: &obws::responses::general::Stats,
    snapshot: &mut HealthSnapshot,
) -> Vec<HealthDelta> {
    let render_lagging = frame_lag_detected(
        &mut snapshot.render_frame_sample,
        FrameCounterSample {
            skipped: stats.render_skipped_frames,
            total: stats.render_total_frames,
        },
    );
    let output_lagging = frame_lag_detected(
        &mut snapshot.output_frame_sample,
        FrameCounterSample {
            skipped: stats.output_skipped_frames,
            total: stats.output_total_frames,
        },
    );
    let render_lag = render_lagging || output_lagging;

    let unchanged = (snapshot.cpu_percent - stats.cpu_usage).abs() <= f64::EPSILON
        && (snapshot.fps - stats.active_fps).abs() <= f64::EPSILON
        && snapshot.render_lag == render_lag;
    if unchanged {
        return vec![];
    }
    snapshot.cpu_percent = stats.cpu_usage;
    snapshot.fps = stats.active_fps;
    snapshot.render_lag = render_lag;
    vec![crate::health::delta(CPU_FPS_METRIC, snapshot)]
}

const BITS_PER_BYTE: u128 = 8;

fn track_bitrate(status: &obws::responses::streaming::StreamStatus, snapshot: &mut HealthSnapshot) {
    if !status.active {
        snapshot.stream_byte_sample = None;
        snapshot.bitrate_kbps = None;
        return;
    }
    let current = StreamByteSample {
        bytes: status.bytes,
        at: status.duration.unsigned_abs(),
    };
    let Some(previous) = snapshot.stream_byte_sample else {
        snapshot.stream_byte_sample = Some(current);
        return;
    };
    if current.at == previous.at {
        return;
    }
    snapshot.stream_byte_sample = Some(current);
    snapshot.bitrate_kbps = bitrate_between(previous, current);
}

fn bitrate_between(previous: StreamByteSample, current: StreamByteSample) -> Option<u32> {
    let sent_bits = u128::from(current.bytes.checked_sub(previous.bytes)?) * BITS_PER_BYTE;
    let millis = current.at.checked_sub(previous.at)?.as_millis();
    let kbps = sent_bits.checked_div(millis)?;
    Some(u32::try_from(kbps).unwrap_or(u32::MAX))
}

pub(crate) fn apply_stream_status_update(
    status: &obws::responses::streaming::StreamStatus,
    snapshot: &mut HealthSnapshot,
) -> Vec<HealthDelta> {
    track_bitrate(status, snapshot);
    let duration = Some(status.duration.unsigned_abs());
    let dropped = u64::from(status.skipped_frames);
    let total = u64::from(status.total_frames);
    let mut deltas = Vec::new();

    if snapshot.stream_active != status.active || snapshot.stream_duration != duration {
        snapshot.stream_active = status.active;
        snapshot.stream_duration = duration;
        deltas.push(crate::health::delta(STREAM_METRIC, snapshot));
    }

    if snapshot.dropped_frames != dropped || snapshot.total_frames != total {
        snapshot.dropped_frames = dropped;
        snapshot.total_frames = total;
        deltas.push(crate::health::delta(DROPPED_METRIC, snapshot));
    }

    deltas
}

pub(crate) fn apply_record_status_update(
    status: &obws::responses::recording::RecordStatus,
    snapshot: &mut HealthSnapshot,
) -> Vec<HealthDelta> {
    let duration = Some(status.duration.unsigned_abs());
    let unchanged = snapshot.record_active == status.active
        && snapshot.record_paused == status.paused
        && snapshot.record_duration == duration;
    if unchanged {
        return vec![];
    }
    snapshot.record_active = status.active;
    snapshot.record_paused = status.paused;
    snapshot.record_duration = duration;
    vec![crate::health::delta(RECORDING_METRIC, snapshot)]
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_platform_core::{BuiltinHealth, HealthMetricId, HealthText, HealthValue};
    use obws::events::{Event as ObsEvent, OutputState};
    use obws::responses::general::Stats;
    use obws::responses::recording::RecordStatus;
    use obws::responses::streaming::StreamStatus;
    use rstest::rstest;
    use serde_json::Value;

    use super::*;
    use crate::vocabulary::messages::{health_active, health_off, health_paused};

    fn kind_and_payload(event: Event) -> (String, Value) {
        (event.kind, event.payload)
    }

    fn metrics(deltas: &[HealthDelta]) -> Vec<HealthMetricId> {
        deltas.iter().map(|d| d.metric.clone()).collect()
    }

    fn stream_status(active: bool, secs: i64, skipped: u32, total: u32) -> StreamStatus {
        StreamStatus {
            active,
            duration: time::Duration::seconds(secs),
            skipped_frames: skipped,
            total_frames: total,
            ..StreamStatus::default()
        }
    }

    fn record_status(active: bool, paused: bool, secs: i64) -> RecordStatus {
        RecordStatus {
            active,
            paused,
            duration: time::Duration::seconds(secs),
            ..RecordStatus::default()
        }
    }

    fn record_state_changed(active: bool, state: OutputState) -> ObsEvent {
        ObsEvent::RecordStateChanged {
            active,
            state,
            path: None,
        }
    }

    fn recording_label(deltas: &[HealthDelta]) -> &HealthText {
        match deltas {
            [
                HealthDelta {
                    metric,
                    new_value: HealthValue::Status { label, .. },
                },
            ] if *metric == RECORDING_METRIC => label,
            other => panic!("expected one recording delta, got {other:?}"),
        }
    }

    type FrameCounters = (u32, u32);

    const IDLE_FRAMES: FrameCounters = (0, 0);
    const SMOOTH: bool = false;
    const LAGGING: bool = true;

    fn stats(cpu: f64, fps: f64, render: FrameCounters, output: FrameCounters) -> Stats {
        Stats {
            cpu_usage: cpu,
            active_fps: fps,
            render_skipped_frames: render.0,
            render_total_frames: render.1,
            output_skipped_frames: output.0,
            output_total_frames: output.1,
            ..Stats::default()
        }
    }

    fn scene_id(name: &str) -> obws::responses::scenes::SceneId {
        obws::responses::scenes::SceneId {
            name: name.to_owned(),
            ..Default::default()
        }
    }

    fn source_id(name: &str) -> obws::responses::sources::SourceId {
        obws::responses::sources::SourceId {
            name: name.to_owned(),
            ..Default::default()
        }
    }

    fn input_id(name: &str) -> obws::responses::inputs::InputId {
        obws::responses::inputs::InputId {
            name: name.to_owned(),
            ..Default::default()
        }
    }

    fn source_info(name: &str, kind: Option<&str>) -> SourceInfo {
        SourceInfo {
            name: name.to_owned(),
            visible: true,
            locked: false,
            audio_db: None,
            kind: kind.map(str::to_owned),
        }
    }

    fn source_names(catalog: &ObsCatalog, scene: &str) -> Vec<String> {
        catalog
            .sources
            .get(scene)
            .map(|items| items.iter().map(|s| s.name.clone()).collect())
            .unwrap_or_default()
    }

    fn scene_item_created(scene: &str, source: &str) -> ObsEvent {
        ObsEvent::SceneItemCreated {
            scene: scene_id(scene),
            source: source_id(source),
            item_id: 7,
            index: 0,
        }
    }

    fn input_created(name: &str, unversioned_kind: &str) -> ObsEvent {
        ObsEvent::InputCreated {
            id: input_id(name),
            kind: format!("{unversioned_kind}_v2"),
            unversioned_kind: unversioned_kind.to_owned(),
            caps: Default::default(),
            settings: json!({}),
            default_settings: json!({}),
        }
    }

    fn mic_in_two_scenes() -> ObsCatalog {
        let mut catalog = ObsCatalog {
            audio_inputs: vec!["Mic".to_owned(), "Desktop Audio".to_owned()],
            ..Default::default()
        };
        catalog.sources.insert(
            "Gameplay".to_owned(),
            vec![
                source_info("Mic", Some("wasapi_input_capture")),
                source_info("Webcam", None),
            ],
        );
        catalog.sources.insert(
            "BRB".to_owned(),
            vec![source_info("Mic", Some("wasapi_input_capture"))],
        );
        catalog
    }

    fn byte_sample(bytes: u64, millis: u64) -> StreamByteSample {
        StreamByteSample {
            bytes,
            at: Duration::from_millis(millis),
        }
    }

    fn sending(bytes: u64, secs: i64) -> StreamStatus {
        StreamStatus {
            bytes,
            ..stream_status(true, secs, 0, 0)
        }
    }

    #[rstest]
    #[case::scene_changed(make_scene_changed_event(None, "Gameplay"))]
    #[case::recording(make_record_event(true, None))]
    #[case::connected(make_connection_connected())]
    #[case::disconnected(make_connection_disconnected("connection_lost", None))]
    #[case::auth_failed(make_connection_auth_failed("rejected"))]
    #[case::visibility(map_scene_item_visibility("Gameplay", "Cam", true))]
    #[case::lock(map_scene_item_lock("Gameplay", "Cam", true))]
    fn constructed_events_come_from_obs(#[case] event: Event) {
        assert_eq!(event.source, EventSource::Obs);
    }

    mod make_scene_changed_event {
        use super::*;

        #[rstest]
        #[case::known_from(Some("Menu"), "Menu")]
        #[case::unknown_from(None, "")]
        fn carries_from_and_to_scene(#[case] from: Option<&str>, #[case] expected_from: &str) {
            assert_eq!(
                kind_and_payload(make_scene_changed_event(from, "Gameplay")),
                (
                    "obs.scene.changed".to_owned(),
                    json!({ "from_scene": expected_from, "to_scene": "Gameplay" })
                )
            );
        }

        #[test]
        fn has_no_cause() {
            assert!(
                make_scene_changed_event(Some("Menu"), "Gameplay")
                    .caused_by
                    .is_none()
            );
        }
    }

    #[rstest]
    #[case::started_without_path(true, None, "obs.recording.started", Value::Null)]
    #[case::stopped_with_path(false, Some("/home/user/recording.mkv"), "obs.recording.stopped", json!("/home/user/recording.mkv"))]
    #[case::stopped_without_path(false, None, "obs.recording.stopped", Value::Null)]
    fn make_record_event_carries_output_path(
        #[case] active: bool,
        #[case] path: Option<&str>,
        #[case] kind: &str,
        #[case] expected_path: Value,
    ) {
        let event = make_record_event(active, path);

        assert_eq!(
            (event.kind.as_str(), &event.payload["output_path"]),
            (kind, &expected_path)
        );
    }

    #[test]
    fn make_connection_connected_has_empty_payload() {
        assert_eq!(
            kind_and_payload(make_connection_connected()),
            ("obs.connection.connected".to_owned(), json!({}))
        );
    }

    #[rstest]
    #[case::free_reason("connection reset by peer", None, json!({ "reason": "connection reset by peer", "detail": null }))]
    #[case::lost_without_detail(crate::vocabulary::fields::connection::reason::CONNECTION_LOST, None, json!({ "reason": "connection_lost", "detail": null }))]
    #[case::lost_with_detail("connection_lost", Some("close code 4009"), json!({ "reason": "connection_lost", "detail": "close code 4009" }))]
    fn make_connection_disconnected_carries_reason_and_detail(
        #[case] reason: &str,
        #[case] detail: Option<&str>,
        #[case] expected: Value,
    ) {
        assert_eq!(
            kind_and_payload(make_connection_disconnected(reason, detail)),
            ("obs.connection.disconnected".to_owned(), expected)
        );
    }

    #[test]
    fn make_connection_auth_failed_carries_error_message() {
        let event = make_connection_auth_failed("authentication rejected");

        assert_eq!(
            (event.kind.as_str(), &event.payload["error_message"]),
            (
                "obs.connection.auth_failed",
                &json!("authentication rejected")
            )
        );
    }

    #[rstest]
    #[case::visible(true)]
    #[case::hidden(false)]
    fn map_scene_item_visibility_carries_scene_source_and_flag(#[case] visible: bool) {
        assert_eq!(
            kind_and_payload(map_scene_item_visibility(
                "Gameplay",
                "Game Capture",
                visible
            )),
            (
                "obs.source.visibility_changed".to_owned(),
                json!({ "scene_name": "Gameplay", "source_name": "Game Capture", "is_visible": visible })
            )
        );
    }

    #[rstest]
    #[case::locked(true)]
    #[case::unlocked(false)]
    fn map_scene_item_lock_carries_scene_source_and_flag(#[case] locked: bool) {
        assert_eq!(
            kind_and_payload(map_scene_item_lock("Gameplay", "Game Capture", locked)),
            (
                "obs.source.lock_changed".to_owned(),
                json!({ "scene_name": "Gameplay", "source_name": "Game Capture", "is_locked": locked })
            )
        );
    }

    #[rstest]
    #[case::record_starting(make_record_state_event(true, &OutputState::Starting, None))]
    #[case::record_stopped(make_record_state_event(false, &OutputState::Stopped, None))]
    #[case::stream_started(make_stream_event(true, &OutputState::Started))]
    #[case::stream_stopped(make_stream_event(false, &OutputState::Stopped))]
    #[case::virtualcam_started(make_virtualcam_event(true, &OutputState::Started))]
    #[case::virtualcam_stopped(make_virtualcam_event(false, &OutputState::Stopped))]
    fn output_events_omit_output_state(#[case] event: Event) {
        assert!(event.payload.get("output_state").is_none());
    }

    mod map_obs_event {
        use super::*;

        #[rstest]
        #[case::enabled(true)]
        #[case::disabled(false)]
        fn studio_mode_event_omits_enabled(#[case] enabled: bool) {
            let mapped = map_obs_event(&ObsEvent::StudioModeStateChanged { enabled }, None)
                .expect("studio mode event maps");

            assert!(mapped.payload.get("enabled").is_none());
        }

        #[rstest]
        #[case::created(
            ObsEvent::SceneItemCreated {
                scene: scene_id("Gameplay"),
                source: source_id("Webcam"),
                item_id: 42,
                index: 3,
            },
            "obs.source.scene_item_created"
        )]
        #[case::removed(
            ObsEvent::SceneItemRemoved {
                scene: scene_id("Gameplay"),
                source: source_id("Webcam"),
                item_id: 42,
            },
            "obs.source.scene_item_removed"
        )]
        fn announces_scene_item_with_scene_source_and_id(
            #[case] event: ObsEvent,
            #[case] kind: &str,
        ) {
            let mapped = map_obs_event(&event, None).expect("scene item event maps");

            assert_eq!(
                kind_and_payload(mapped),
                (
                    kind.to_owned(),
                    json!({ "scene_name": "Gameplay", "source_name": "Webcam", "item_id": 42 })
                )
            );
        }
    }

    mod stream_status_poll {
        use super::*;

        #[test]
        fn emits_stream_and_dropped_deltas_on_first_reading() {
            let mut snapshot = HealthSnapshot::default();

            let deltas =
                apply_stream_status_update(&stream_status(true, 3_720, 5, 1_000), &mut snapshot);

            assert_eq!(metrics(&deltas), vec![STREAM_METRIC, DROPPED_METRIC]);
        }

        #[test]
        fn stores_first_reading_in_snapshot() {
            let mut snapshot = HealthSnapshot::default();

            apply_stream_status_update(&stream_status(true, 3_720, 5, 1_000), &mut snapshot);

            assert_eq!(
                (
                    snapshot.stream_active,
                    snapshot.stream_duration,
                    snapshot.dropped_frames,
                    snapshot.total_frames
                ),
                (true, Some(Duration::from_secs(3_720)), 5, 1_000)
            );
        }

        #[test]
        fn emits_nothing_when_reading_repeats() {
            let mut snapshot = HealthSnapshot::default();
            let status = stream_status(true, 90, 0, 300);
            apply_stream_status_update(&status, &mut snapshot);

            assert!(apply_stream_status_update(&status, &mut snapshot).is_empty());
        }

        #[test]
        fn emits_only_stream_delta_when_frame_counts_hold() {
            let mut snapshot = HealthSnapshot::default();
            apply_stream_status_update(&stream_status(true, 90, 2, 300), &mut snapshot);

            let deltas =
                apply_stream_status_update(&stream_status(true, 120, 2, 300), &mut snapshot);

            assert_eq!(metrics(&deltas), vec![STREAM_METRIC]);
        }

        #[test]
        fn clears_duration_when_stream_stops() {
            let mut snapshot = HealthSnapshot::default();
            apply_stream_status_update(&stream_status(true, 600, 0, 900), &mut snapshot);

            apply_stream_status_update(&stream_status(false, 0, 0, 900), &mut snapshot);

            assert_eq!(
                (snapshot.stream_active, snapshot.stream_duration),
                (false, Some(Duration::ZERO))
            );
        }

        #[test]
        fn reports_bitrate_since_previous_reading() {
            let mut snapshot = HealthSnapshot::default();

            apply_stream_status_update(&sending(0, 10), &mut snapshot);
            apply_stream_status_update(&sending(750_000, 11), &mut snapshot);

            assert_eq!(snapshot.bitrate_kbps, Some(6_000));
        }
    }

    mod record_status_poll {
        use super::*;

        #[test]
        fn emits_recording_delta_when_started() {
            let mut snapshot = HealthSnapshot::default();

            let deltas = apply_record_status_update(&record_status(true, false, 30), &mut snapshot);

            assert_eq!(metrics(&deltas), vec![RECORDING_METRIC]);
        }

        #[test]
        fn emits_recording_delta_when_paused() {
            let mut snapshot = HealthSnapshot::default();
            apply_record_status_update(&record_status(true, false, 30), &mut snapshot);

            let deltas = apply_record_status_update(&record_status(true, true, 30), &mut snapshot);

            assert_eq!(
                (metrics(&deltas), snapshot.record_paused),
                (vec![RECORDING_METRIC], true)
            );
        }

        #[test]
        fn emits_nothing_when_reading_repeats() {
            let mut snapshot = HealthSnapshot::default();
            apply_record_status_update(&record_status(true, true, 30), &mut snapshot);

            assert!(
                apply_record_status_update(&record_status(true, true, 30), &mut snapshot)
                    .is_empty()
            );
        }
    }

    mod record_state_event {
        use super::*;

        #[rstest]
        #[case::paused(OutputState::Paused, false, health_paused(), true)]
        #[case::resumed(OutputState::Resumed, true, health_active(), false)]
        fn repaints_recording_tile(
            #[case] state: OutputState,
            #[case] was_paused: bool,
            #[case] label: forge_types::MessageRef,
            #[case] paused: bool,
        ) {
            let mut snapshot = HealthSnapshot {
                record_active: true,
                record_paused: was_paused,
                ..HealthSnapshot::default()
            };

            let deltas = apply_health_update(&record_state_changed(true, state), &mut snapshot);

            assert_eq!(
                (recording_label(&deltas), snapshot.record_paused),
                (&label.into(), paused)
            );
        }

        #[test]
        fn clears_paused_flag_when_stopped() {
            let mut snapshot = HealthSnapshot {
                record_active: true,
                record_paused: true,
                ..HealthSnapshot::default()
            };

            let deltas = apply_health_update(
                &record_state_changed(false, OutputState::Stopped),
                &mut snapshot,
            );

            assert_eq!(
                (recording_label(&deltas), snapshot.record_paused),
                (&health_off().into(), false)
            );
        }

        #[rstest]
        #[case::paused_while_paused(true, true, OutputState::Paused)]
        #[case::stopped_while_stopped(false, false, OutputState::Stopped)]
        fn emits_nothing_when_state_is_unchanged(
            #[case] active: bool,
            #[case] paused: bool,
            #[case] state: OutputState,
        ) {
            let mut snapshot = HealthSnapshot {
                record_active: active,
                record_paused: paused,
                ..HealthSnapshot::default()
            };

            assert!(
                apply_health_update(&record_state_changed(active, state), &mut snapshot).is_empty()
            );
        }
    }

    mod stats_poll {
        use super::*;

        #[test]
        fn emits_cpu_delta_only_when_shown_figure_changes() {
            let mut snapshot = HealthSnapshot::default();

            for (reading, emits, step) in [
                (
                    stats(12.5, 60.0, IDLE_FRAMES, IDLE_FRAMES),
                    true,
                    "first reading",
                ),
                (
                    stats(12.5, 60.0, IDLE_FRAMES, IDLE_FRAMES),
                    false,
                    "identical reading",
                ),
                (
                    stats(13.0, 60.0, IDLE_FRAMES, IDLE_FRAMES),
                    true,
                    "cpu moved",
                ),
                (
                    stats(13.0, 59.0, IDLE_FRAMES, IDLE_FRAMES),
                    true,
                    "fps moved",
                ),
                (
                    stats(13.0, 59.0, (60, 600), IDLE_FRAMES),
                    true,
                    "lag verdict flipped",
                ),
                (
                    stats(13.0, 59.0, (120, 1_200), IDLE_FRAMES),
                    false,
                    "still lagging",
                ),
            ] {
                let expected = if emits { vec![CPU_FPS_METRIC] } else { vec![] };
                assert_eq!(
                    metrics(&apply_stats_update(&reading, &mut snapshot)),
                    expected,
                    "{step}"
                );
            }
        }

        #[rstest]
        #[case::first_poll_has_no_verdict(vec![((500, 10_000), IDLE_FRAMES, SMOOTH)])]
        #[case::stray_skip_stays_smooth(vec![
            (IDLE_FRAMES, IDLE_FRAMES, SMOOTH),
            ((1, 120), IDLE_FRAMES, SMOOTH),
        ])]
        #[case::sustained_skip_lags(vec![
            (IDLE_FRAMES, IDLE_FRAMES, SMOOTH),
            ((30, 600), IDLE_FRAMES, LAGGING),
        ])]
        #[case::threshold_boundary(vec![
            (IDLE_FRAMES, IDLE_FRAMES, SMOOTH),
            ((1, 100), IDLE_FRAMES, SMOOTH),
            ((3, 200), IDLE_FRAMES, LAGGING),
        ])]
        #[case::clean_interval_clears(vec![
            (IDLE_FRAMES, IDLE_FRAMES, SMOOTH),
            ((30, 600), IDLE_FRAMES, LAGGING),
            ((30, 1_200), IDLE_FRAMES, SMOOTH),
        ])]
        #[case::skip_counter_reset_rebaselines(vec![
            ((100, 5_000), IDLE_FRAMES, SMOOTH),
            ((30, 600), IDLE_FRAMES, SMOOTH),
            ((60, 1_200), IDLE_FRAMES, LAGGING),
        ])]
        #[case::frame_counter_reset_rebaselines(vec![
            ((0, 5_000), IDLE_FRAMES, SMOOTH),
            ((0, 600), IDLE_FRAMES, SMOOTH),
            ((30, 1_200), IDLE_FRAMES, LAGGING),
        ])]
        #[case::empty_interval_is_smooth(vec![
            ((10, 500), IDLE_FRAMES, SMOOTH),
            ((10, 500), IDLE_FRAMES, SMOOTH),
            ((15, 500), IDLE_FRAMES, SMOOTH),
        ])]
        #[case::render_skip_alone_lags(vec![
            (IDLE_FRAMES, IDLE_FRAMES, SMOOTH),
            ((30, 600), (0, 600), LAGGING),
        ])]
        #[case::output_skip_alone_lags(vec![
            (IDLE_FRAMES, IDLE_FRAMES, SMOOTH),
            ((0, 600), (30, 600), LAGGING),
        ])]
        #[case::silent_poll_advances_baseline(vec![
            (IDLE_FRAMES, IDLE_FRAMES, SMOOTH),
            ((0, 10_000), IDLE_FRAMES, SMOOTH),
            ((60, 10_600), IDLE_FRAMES, LAGGING),
        ])]
        fn judges_render_lag_on_interval_skip_share(
            #[case] polls: Vec<(FrameCounters, FrameCounters, bool)>,
        ) {
            let mut snapshot = HealthSnapshot::default();
            for (poll, (render, output, expected)) in polls.into_iter().enumerate() {
                apply_stats_update(&stats(12.5, 60.0, render, output), &mut snapshot);
                assert_eq!(snapshot.render_lag, expected, "poll {poll}");
            }
        }
    }

    #[test]
    fn stream_state_event_flips_active_flag_keeping_polled_duration() {
        let mut snapshot = HealthSnapshot::default();
        apply_stream_status_update(&stream_status(true, 600, 0, 900), &mut snapshot);

        let deltas = apply_health_update(
            &ObsEvent::StreamStateChanged {
                active: false,
                state: OutputState::Stopped,
            },
            &mut snapshot,
        );

        assert_eq!(
            (
                metrics(&deltas),
                snapshot.stream_active,
                snapshot.stream_duration
            ),
            (vec![STREAM_METRIC], false, Some(Duration::from_secs(600)))
        );
    }

    #[test]
    fn health_deltas_target_declared_metrics() {
        let declared: Vec<HealthMetricId> =
            crate::client::ObsClient::new_for_test("localhost:4455".to_owned())
                .metrics()
                .into_iter()
                .map(|metric| metric.id)
                .collect();
        let mut snapshot = HealthSnapshot::default();

        let mut deltas =
            apply_stream_status_update(&stream_status(true, 60, 3, 600), &mut snapshot);
        deltas.extend(apply_record_status_update(
            &record_status(true, false, 10),
            &mut snapshot,
        ));
        deltas.extend(apply_stats_update(
            &stats(10.0, 60.0, IDLE_FRAMES, IDLE_FRAMES),
            &mut snapshot,
        ));
        deltas.extend(apply_health_update(
            &record_state_changed(false, OutputState::Stopped),
            &mut snapshot,
        ));

        assert!(!deltas.is_empty());
        for delta in &deltas {
            assert!(
                declared.contains(&delta.metric),
                "undeclared {}",
                delta.metric
            );
        }
    }

    mod catalog_update {
        use super::*;

        #[test]
        fn adds_scene_item_once_when_repeated() {
            let mut catalog = ObsCatalog::default();

            apply_catalog_update(&scene_item_created("Gameplay", "Webcam"), &mut catalog);
            apply_catalog_update(&scene_item_created("Gameplay", "Webcam"), &mut catalog);

            assert_eq!(source_names(&catalog, "Gameplay"), vec!["Webcam"]);
        }

        #[rstest]
        #[case::scene_created(ObsEvent::SceneCreated { id: scene_id("Intro"), is_group: false }, true)]
        #[case::scene_removed(ObsEvent::SceneRemoved { id: scene_id("Absent"), is_group: false }, true)]
        #[case::collection_changing(ObsEvent::CurrentSceneCollectionChanging { name: "Collab".to_owned() }, true)]
        #[case::collection_changed(ObsEvent::CurrentSceneCollectionChanged { name: "Collab".to_owned() }, true)]
        #[case::studio_mode_off(ObsEvent::StudioModeStateChanged { enabled: false }, true)]
        #[case::studio_mode_on(ObsEvent::StudioModeStateChanged { enabled: true }, false)]
        #[case::lock_changed(
            ObsEvent::SceneItemLockStateChanged { scene: scene_id("Gameplay"), item_id: 1, locked: true },
            false
        )]
        #[case::profile_changed(ObsEvent::CurrentProfileChanged { name: "Collab".to_owned() }, false)]
        fn moves_revision_only_when_applied(#[case] event: ObsEvent, #[case] applied: bool) {
            let mut catalog = ObsCatalog::default();

            let reported = apply_catalog_update(&event, &mut catalog);

            assert_eq!((reported, catalog.revision), (applied, u64::from(applied)));
        }

        #[test]
        fn wraps_revision_at_u64_max() {
            let mut catalog = ObsCatalog {
                revision: u64::MAX,
                ..ObsCatalog::default()
            };

            apply_catalog_update(
                &ObsEvent::SceneCreated {
                    id: scene_id("Intro"),
                    is_group: false,
                },
                &mut catalog,
            );

            assert_eq!(catalog.revision, 0);
        }

        #[test]
        fn scene_item_removal_keeps_source_in_other_scenes() {
            let mut catalog = ObsCatalog::default();
            catalog
                .sources
                .insert("Gameplay".to_owned(), vec![source_info("Webcam", None)]);
            catalog
                .sources
                .insert("BRB".to_owned(), vec![source_info("Webcam", None)]);

            apply_catalog_update(
                &ObsEvent::SceneItemRemoved {
                    scene: scene_id("Gameplay"),
                    source: source_id("Webcam"),
                    item_id: 7,
                },
                &mut catalog,
            );

            assert_eq!(
                (
                    source_names(&catalog, "Gameplay"),
                    source_names(&catalog, "BRB")
                ),
                (Vec::<String>::new(), vec!["Webcam".to_owned()])
            );
        }

        #[rstest]
        #[case::capture_input("wasapi_input_capture", vec!["Mic"])]
        #[case::browser_source("browser_source", Vec::new())]
        fn adds_only_capture_input_to_audio_roster(
            #[case] kind: &str,
            #[case] expected: Vec<&str>,
        ) {
            let mut catalog = ObsCatalog::default();

            apply_catalog_update(&input_created("Mic", kind), &mut catalog);

            assert_eq!(catalog.audio_inputs, expected);
        }

        #[test]
        fn adds_audio_input_once_when_repeated() {
            let mut catalog = ObsCatalog::default();

            apply_catalog_update(&input_created("Mic", "wasapi_input_capture"), &mut catalog);
            apply_catalog_update(&input_created("Mic", "wasapi_input_capture"), &mut catalog);

            assert_eq!(catalog.audio_inputs, vec!["Mic"]);
        }

        #[test]
        fn input_removal_purges_roster_and_scenes() {
            let mut catalog = mic_in_two_scenes();

            apply_catalog_update(
                &ObsEvent::InputRemoved {
                    id: input_id("Mic"),
                },
                &mut catalog,
            );

            assert_eq!(
                (
                    catalog.audio_inputs.clone(),
                    source_names(&catalog, "Gameplay"),
                    source_names(&catalog, "BRB")
                ),
                (
                    vec!["Desktop Audio".to_owned()],
                    vec!["Webcam".to_owned()],
                    Vec::new()
                )
            );
        }

        #[test]
        fn input_rename_follows_roster_and_scenes() {
            let mut catalog = mic_in_two_scenes();

            apply_catalog_update(
                &ObsEvent::InputNameChanged {
                    uuid: Default::default(),
                    old_name: "Mic".to_owned(),
                    new_name: "Studio Mic".to_owned(),
                },
                &mut catalog,
            );

            assert_eq!(
                (
                    catalog.audio_inputs.clone(),
                    source_names(&catalog, "Gameplay"),
                    source_names(&catalog, "BRB")
                ),
                (
                    vec!["Studio Mic".to_owned(), "Desktop Audio".to_owned()],
                    vec!["Studio Mic".to_owned(), "Webcam".to_owned()],
                    vec!["Studio Mic".to_owned()]
                )
            );
        }

        #[test]
        fn volume_change_sets_level_in_every_scene() {
            let mut catalog = mic_in_two_scenes();

            apply_catalog_update(
                &ObsEvent::InputVolumeChanged {
                    id: input_id("Mic"),
                    mul: 0.25,
                    db: -12.5,
                },
                &mut catalog,
            );

            let level = |scene: &str, source: &str| {
                catalog.sources[scene]
                    .iter()
                    .find(|s| s.name == source)
                    .and_then(|s| s.audio_db)
            };
            assert_eq!(
                (
                    level("Gameplay", "Mic"),
                    level("BRB", "Mic"),
                    level("Gameplay", "Webcam")
                ),
                (Some(-12.5), Some(-12.5), None)
            );
        }

        #[rstest]
        #[case::leaving_clears(false, None)]
        #[case::entering_keeps(true, Some("BRB"))]
        fn clears_preview_scene_only_when_leaving_studio_mode(
            #[case] enabled: bool,
            #[case] expected: Option<&str>,
        ) {
            let mut catalog = ObsCatalog {
                current_preview_scene: Some("BRB".to_owned()),
                ..ObsCatalog::default()
            };

            apply_catalog_update(&ObsEvent::StudioModeStateChanged { enabled }, &mut catalog);

            assert_eq!(catalog.current_preview_scene.as_deref(), expected);
        }
    }

    #[rstest]
    #[case::six_mbps(byte_sample(0, 0), byte_sample(750_000, 1_000), Some(6_000))]
    #[case::nothing_sent(byte_sample(100, 1_000), byte_sample(100, 3_000), Some(0))]
    #[case::saturates(byte_sample(0, 0), byte_sample(u64::MAX, 1), Some(u32::MAX))]
    #[case::byte_counter_back(byte_sample(1_000, 1_000), byte_sample(999, 2_000), None)]
    #[case::clock_back(byte_sample(0, 2_000), byte_sample(1_000, 1_000), None)]
    #[case::no_time(byte_sample(0, 1_000), byte_sample(1_000, 1_000), None)]
    #[case::sub_millisecond(
        byte_sample(0, 1_000),
        StreamByteSample { bytes: 1_000, at: Duration::from_micros(1_000_500) },
        None
    )]
    fn bitrate_between_computes_bits_per_millisecond(
        #[case] previous: StreamByteSample,
        #[case] current: StreamByteSample,
        #[case] expected: Option<u32>,
    ) {
        assert_eq!(bitrate_between(previous, current), expected);
    }

    mod track_bitrate {
        use super::*;

        #[test]
        fn sets_baseline_on_first_sample() {
            let mut snapshot = HealthSnapshot::default();

            track_bitrate(&sending(5_000, 10), &mut snapshot);

            assert_eq!(
                (snapshot.stream_byte_sample, snapshot.bitrate_kbps),
                (Some(byte_sample(5_000, 10_000)), None)
            );
        }

        #[test]
        fn clears_bitrate_when_stream_is_inactive() {
            let mut snapshot = HealthSnapshot::default();
            track_bitrate(&sending(0, 10), &mut snapshot);
            track_bitrate(&sending(750_000, 11), &mut snapshot);

            track_bitrate(&stream_status(false, 0, 0, 0), &mut snapshot);

            assert_eq!(
                (snapshot.stream_byte_sample, snapshot.bitrate_kbps),
                (None, None)
            );
        }

        #[test]
        fn keeps_bitrate_when_timestamp_repeats() {
            let mut snapshot = HealthSnapshot::default();
            track_bitrate(&sending(0, 10), &mut snapshot);
            track_bitrate(&sending(750_000, 11), &mut snapshot);

            track_bitrate(&sending(900_000, 11), &mut snapshot);

            assert_eq!(
                (snapshot.stream_byte_sample, snapshot.bitrate_kbps),
                (Some(byte_sample(750_000, 11_000)), Some(6_000))
            );
        }

        #[test]
        fn clears_rate_when_stream_restarts() {
            let mut snapshot = HealthSnapshot::default();
            track_bitrate(&sending(0, 100), &mut snapshot);
            track_bitrate(&sending(750_000, 101), &mut snapshot);

            track_bitrate(&sending(1_000, 1), &mut snapshot);

            assert_eq!(snapshot.bitrate_kbps, None);
        }

        #[test]
        fn measures_from_restarted_stream_baseline() {
            let mut snapshot = HealthSnapshot::default();
            track_bitrate(&sending(0, 100), &mut snapshot);
            track_bitrate(&sending(750_000, 101), &mut snapshot);
            track_bitrate(&sending(1_000, 1), &mut snapshot);

            track_bitrate(&sending(376_000, 2), &mut snapshot);

            assert_eq!(snapshot.bitrate_kbps, Some(3_000));
        }
    }
}
