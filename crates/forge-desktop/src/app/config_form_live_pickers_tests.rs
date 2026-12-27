use std::sync::Arc;

use forge_host::{BuiltinRegistry, ObsInstallSeed, VTubeInstallSeed};
use forge_storage::CredentialsRepo;
use forge_storage::test_support::MemoryCredentials;
use forge_vtube::{VTubeClient, VTubeConfig};
use futures_util::{SinkExt as _, StreamExt as _};
use gpui::TestAppContext;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio_tungstenite::tungstenite::Message;

use forge_components::InputEvent;
use forge_form_kit::{
    ChoiceOption, ChoiceSupport, CollectionChoices, ConfigField, FieldCapabilities, FoldContext,
    collect_field_values, fold_config_field, resolve_options,
};
use forge_registry::FormField;
use forge_types::Variant;
use gpui::{AppContext as _, Context};
use rstest::rstest;

#[path = "../../../forge-obs/tests/common/mod.rs"]
mod fake_obs;

use fake_obs::{
    Recorder, Reply, SCENE_UUID, Seen, completes_every_handshake, connect_to, settle_until_async,
    spawn_fake_obs, standard_reply,
};

type FieldConfig = std::collections::BTreeMap<String, Variant>;

struct Host;

fn ignore_commit(_: &mut Host, _: &InputEvent, _: &mut Context<Host>) {}

fn config(entries: &[(&str, Variant)]) -> FieldConfig {
    entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

fn dynamic_select(options_key: &'static str) -> FormField {
    FormField::DynamicSelect {
        key: "target",
        label: "Target",
        options_key,
    }
}

fn build(
    cx: &mut TestAppContext,
    spec: &FormField,
    defaults: &FieldConfig,
    config: &FieldConfig,
    typed: &str,
) -> (gpui::Entity<Host>, Vec<ConfigField>) {
    let host = cx.update(|cx| cx.new(|_| Host));
    let fields = host.update(cx, |_, cx| {
        let palette = forge_components::ThemeId::ForgeDefault.palette();
        let ctx = FoldContext {
            kind_id: "",
            config,
            defaults,
            palette: &palette,
            capabilities: FieldCapabilities::inline(ChoiceSupport::Text),
            on_committed: ignore_commit as fn(&mut Host, &InputEvent, &mut Context<Host>),
        };
        let mut fields = Vec::new();
        fold_config_field(spec, None, &ctx, &mut fields, cx);
        fields
    });
    host.update(cx, |_, cx| {
        for field in &fields {
            if let ConfigField::Input { input, .. } = field {
                input.update(cx, |field, cx| field.set_content(typed.to_owned(), cx));
            }
        }
    });
    (host, fields)
}

fn collected(cx: &mut TestAppContext, fields: &[ConfigField], seed: &FieldConfig) -> FieldConfig {
    let mut buffer = seed.clone();
    cx.update(|cx| collect_field_values(fields, &mut buffer, cx));
    buffer
}

const SAVED_KEY: &str = "target";
const OBS_SCENES_KEY: &str = "obs.scene_names";
const VTUBE_HOTKEYS_KEY: &str = "vtube.hotkey_ids";

#[derive(Clone, Copy)]
enum LetGo {
    Clear,
    DisconnectLive,
}

fn current_thread_runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

struct Picker {
    _host: gpui::Entity<Host>,
    fields: Vec<ConfigField>,
    choices: CollectionChoices,
    builtins: BuiltinRegistry,
    saved: FieldConfig,
}

impl Picker {
    fn open(
        cx: &mut TestAppContext,
        options_key: &'static str,
        saved_value: &str,
        builtins: &BuiltinRegistry,
    ) -> Self {
        let spec = dynamic_select(options_key);
        let saved = config(&[(SAVED_KEY, forge_types::Variant::String(saved_value.into()))]);
        let (host, fields) = build(cx, &spec, &Default::default(), &saved, "");
        Self {
            _host: host,
            fields,
            choices: CollectionChoices::for_specs(&[spec]),
            builtins: builtins.clone(),
            saved,
        }
    }

    fn reload(&mut self, rt: &Runtime) -> Vec<ChoiceOption> {
        let keys = self.choices.option_keys();
        let options = rt.block_on(resolve_options(self.builtins.clone(), keys));
        self.choices.refresh(&mut self.fields, &options, None);
        match self.fields.as_slice() {
            [ConfigField::Choice { options, .. }] => options.clone(),
            _ => panic!("the select did not fold into a single choice"),
        }
    }

    fn reload_until_offered(&mut self, rt: &Runtime) -> Vec<ChoiceOption> {
        let keys = self.choices.option_keys();
        let builtins = &self.builtins;
        rt.block_on(settle_until_async(
            "the integration offered its names",
            || {
                let offered = resolve_options(builtins.clone(), keys.clone());
                async move { offered.await.values().all(|list| !list.is_empty()) }
            },
        ));
        self.reload(rt)
    }

    fn collected(&self, cx: &mut TestAppContext) -> FieldConfig {
        collected(cx, &self.fields, &FieldConfig::new())
    }
}

fn pair(value: &str, label: &str) -> ChoiceOption {
    ChoiceOption::new(value, label)
}

fn studio_with_two_scenes(seen: Seen<'_>) -> Reply {
    match seen.request_type {
        "GetSceneList" => Reply::Answer(json!({
            "scenes": [
                { "sceneName": "Main", "sceneUuid": SCENE_UUID, "sceneIndex": 0 },
                { "sceneName": "Intro", "sceneUuid": SCENE_UUID, "sceneIndex": 1 },
            ],
        })),
        other => standard_reply(other),
    }
}

struct ObsStudio {
    _fake: fake_obs::FakeObs,
    rt: Runtime,
    seed: ObsInstallSeed,
    picker: Picker,
    before_install: Vec<ChoiceOption>,
    installed: Vec<ChoiceOption>,
}

fn obs_studio_installed(cx: &mut TestAppContext) -> ObsStudio {
    let rt = current_thread_runtime();
    let builtins = BuiltinRegistry::default();
    let seed = ObsInstallSeed::new(builtins.clone());
    let fake = rt.block_on(spawn_fake_obs(
        completes_every_handshake,
        Arc::new(studio_with_two_scenes),
    ));
    let mut picker = Picker::open(cx, OBS_SCENES_KEY, "Intro", &builtins);
    let before_install = picker.reload(&rt);
    let client = rt.block_on(connect_to(&fake, &Recorder::default()));
    seed.install(client);
    let installed = picker.reload_until_offered(&rt);
    ObsStudio {
        _fake: fake,
        rt,
        seed,
        picker,
        before_install,
        installed,
    }
}

impl ObsStudio {
    fn let_go(&mut self, let_go: LetGo) -> Vec<ChoiceOption> {
        match let_go {
            LetGo::Clear => self.seed.clear(),
            LetGo::DisconnectLive => self.rt.block_on(self.seed.disconnect_live()),
        }
        self.picker.reload(&self.rt)
    }
}

mod obs_scene_picker {
    use super::*;

    #[test]
    fn fills_with_scene_names_once_client_is_installed() {
        let mut cx = TestAppContext::single();

        let studio = obs_studio_installed(&mut cx);

        assert_eq!(
            (studio.before_install, studio.installed),
            (
                Vec::new(),
                vec![pair("Main", "Main"), pair("Intro", "Intro")]
            )
        );
    }

    #[rstest]
    #[case::clear(LetGo::Clear)]
    #[case::disconnect_live(LetGo::DisconnectLive)]
    fn empties_once_client_is_let_go(#[case] let_go: LetGo) {
        let mut cx = TestAppContext::single();
        let mut studio = obs_studio_installed(&mut cx);

        let after = studio.let_go(let_go);

        assert_eq!(after, Vec::new());
    }

    #[rstest]
    #[case::clear(LetGo::Clear)]
    #[case::disconnect_live(LetGo::DisconnectLive)]
    fn keeps_saved_value_once_client_is_let_go(#[case] let_go: LetGo) {
        let mut cx = TestAppContext::single();
        let mut studio = obs_studio_installed(&mut cx);

        studio.let_go(let_go);

        assert_eq!(studio.picker.collected(&mut cx), studio.picker.saved);
    }
}

fn vts_frame(request: &Value, data: Value) -> Value {
    let request_type = request["messageType"].as_str().unwrap_or_default();
    json!({
        "apiName": "VTubeStudioPublicAPI",
        "apiVersion": "1.0",
        "requestID": request["requestID"],
        "messageType": request_type.replace("Request", "Response"),
        "data": data,
    })
}

fn vts_answer(request_type: &str) -> Value {
    match request_type {
        "AuthenticationTokenRequest" => json!({ "authenticationToken": "fake-token" }),
        "AuthenticationRequest" => json!({ "authenticated": true, "reason": "" }),
        "HotkeysInCurrentModelRequest" => json!({
            "availableHotkeys": [
                { "hotkeyID": "h-wave", "name": "Wave" },
                { "hotkeyID": "h-spin", "name": "Spin" },
            ],
        }),
        _ => json!({}),
    }
}

async fn serve_fake_vts(listener: TcpListener) {
    while let Ok((stream, _)) = listener.accept().await {
        let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
            continue;
        };
        tokio::spawn(async move {
            while let Some(Ok(message)) = socket.next().await {
                let Message::Text(text) = message else {
                    continue;
                };
                let request: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
                let request_type = request["messageType"].as_str().unwrap_or_default();
                let reply = vts_frame(&request, vts_answer(request_type));
                if socket.send(Message::text(reply.to_string())).await.is_err() {
                    return;
                }
            }
        });
    }
}

fn connected_vtube_client(rt: &Runtime) -> Arc<VTubeClient> {
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}", listener.local_addr().unwrap());
        tokio::spawn(serve_fake_vts(listener));
        let creds: Arc<dyn CredentialsRepo> = Arc::new(MemoryCredentials::default());
        Arc::new(VTubeClient::connect(
            VTubeConfig {
                endpoint,
                ..VTubeConfig::default()
            },
            Arc::new(Recorder::default()),
            creds,
        ))
    })
}

struct VTubeStudio {
    rt: Runtime,
    seed: VTubeInstallSeed,
    picker: Picker,
    before_install: Vec<ChoiceOption>,
    installed: Vec<ChoiceOption>,
}

fn vtube_studio_installed(cx: &mut TestAppContext) -> VTubeStudio {
    let rt = current_thread_runtime();
    let builtins = BuiltinRegistry::default();
    let seed = VTubeInstallSeed::new(builtins.clone());
    let mut picker = Picker::open(cx, VTUBE_HOTKEYS_KEY, "h-spin", &builtins);
    let before_install = picker.reload(&rt);
    seed.install(connected_vtube_client(&rt));
    let installed = picker.reload_until_offered(&rt);
    VTubeStudio {
        rt,
        seed,
        picker,
        before_install,
        installed,
    }
}

impl VTubeStudio {
    fn let_go(&mut self, let_go: LetGo) -> Vec<ChoiceOption> {
        match let_go {
            LetGo::Clear => self.seed.clear(),
            LetGo::DisconnectLive => self.rt.block_on(self.seed.disconnect_live()),
        }
        self.picker.reload(&self.rt)
    }
}

mod vtube_hotkey_picker {
    use super::*;

    #[test]
    fn fills_with_hotkeys_once_client_is_installed() {
        let mut cx = TestAppContext::single();

        let studio = vtube_studio_installed(&mut cx);

        assert_eq!(
            (studio.before_install, studio.installed),
            (
                Vec::new(),
                vec![pair("h-wave", "Wave"), pair("h-spin", "Spin")]
            )
        );
    }

    #[rstest]
    #[case::clear(LetGo::Clear)]
    #[case::disconnect_live(LetGo::DisconnectLive)]
    fn empties_once_client_is_let_go(#[case] let_go: LetGo) {
        let mut cx = TestAppContext::single();
        let mut studio = vtube_studio_installed(&mut cx);

        let after = studio.let_go(let_go);

        assert_eq!(after, Vec::new());
    }

    #[rstest]
    #[case::clear(LetGo::Clear)]
    #[case::disconnect_live(LetGo::DisconnectLive)]
    fn keeps_saved_value_once_client_is_let_go(#[case] let_go: LetGo) {
        let mut cx = TestAppContext::single();
        let mut studio = vtube_studio_installed(&mut cx);

        studio.let_go(let_go);

        assert_eq!(studio.picker.collected(&mut cx), studio.picker.saved);
    }
}

fn integration_sub_actions() -> forge_registry::SubActionRegistry {
    let mut reg = forge_registry::SubActionRegistry::new();
    forge_obs::register_obs_sub_actions(&mut reg, forge_obs::SwitchableObsSink::new()).unwrap();
    forge_vtube::register_vtube_sub_actions(&mut reg, forge_vtube::SwitchableVTubeSink::new())
        .unwrap();
    reg
}

fn dynamic_select_keys(field: &FormField, out: &mut Vec<(String, &'static str)>, id: &str) {
    match field {
        FormField::DynamicSelect { options_key, .. } => out.push((id.to_owned(), options_key)),
        FormField::Optional { inner, .. } => dynamic_select_keys(inner, out, id),
        _ => {}
    }
}

#[test]
fn every_obs_vtube_sub_action_picker_reaches_integration_resolver() {
    let reg = integration_sub_actions();
    let mut declared = Vec::new();
    for runner in reg.all() {
        for field in runner.config_fields() {
            dynamic_select_keys(&field, &mut declared, runner.id());
        }
    }

    assert!(!declared.is_empty());
    let internal_or_unserved: Vec<&(String, &str)> = declared
        .iter()
        .filter(|(_, key)| {
            !key.starts_with("forge.") && !forge_form_kit::names_integration_data(key)
        })
        .filter(|(_, key)| forge_registry::InternalNamespace::from_options_key(key).is_none())
        .collect();
    assert_eq!(internal_or_unserved, Vec::<&(String, &str)>::new());
}
