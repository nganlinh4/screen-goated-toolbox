//! JNI bridge exporting the 9 `ControlCoreNative` entrypoints for Android.

pub mod batch_protocol;
pub mod protocol;
pub mod vet_protocol;

#[cfg(test)]
mod contract_tests;
#[cfg(test)]
mod regression_tests;

#[cfg(feature = "jni")]
mod host_impl;
#[cfg(feature = "jni")]
mod host_ui;

#[cfg(feature = "jni")]
mod exports {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
    use std::sync::{Arc, LazyLock, Mutex};

    use jni::EnvUnowned;
    use jni::errors::LogErrorAndDefault;
    use jni::objects::{JByteArray, JClass, JObject};
    use jni::sys::{jboolean, jint, jlong};

    use super::batch_protocol::{WireBatchPassCheckRequest, encode_batch_pass_result};
    use super::host_impl::{JniCallback, build_jni_host};
    use super::protocol::{
        PROTOCOL_VERSION, SessionConfig, decode_pcm16_le, decode_stopped, encode_err_coded, ops,
        validate_non_empty_utf8,
    };
    use super::vet_protocol::{WireVetResolvedTargetRequest, encode_vet_result};
    use crate::hands_shared::{PassObservation, ask_pass};
    use crate::host::Cancel;
    use crate::judge::Judge;
    use crate::session::project::vet::check_resolved_target;
    use crate::session::{SessionHandle, SessionInputs};
    use crate::types::{Stopped, Trouble};

    struct SessionEntry {
        session: Arc<SessionHandle>,
        judge: Option<Judge>,
        cancel: Cancel,
        hands_generation: Arc<AtomicU64>,
    }

    static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);
    static SESSIONS: LazyLock<Mutex<HashMap<i64, Arc<SessionEntry>>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    fn get_entry(handle: jlong) -> Option<Arc<SessionEntry>> {
        SESSIONS
            .lock()
            .ok()
            .and_then(|map| map.get(&handle).cloned())
    }

    fn get_session(handle: jlong) -> Option<Arc<SessionHandle>> {
        get_entry(handle).map(|entry| Arc::clone(&entry.session))
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeProtocolVersion<
        'local,
    >(
        _env: EnvUnowned<'local>,
        _class: JClass<'local>,
    ) -> jint {
        PROTOCOL_VERSION
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeStartSession<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        config_json: JByteArray<'local>,
        host_callback: JObject<'local>,
    ) -> jlong {
        env.with_env(|env| -> jni::errors::Result<jlong> {
            let cfg_bytes = match env.convert_byte_array(config_json) {
                Ok(bytes) => bytes,
                Err(_) => return Ok(0),
            };
            let vm = env.get_java_vm()?;
            let global_cb = env.new_global_ref(host_callback)?;
            let callback = JniCallback::new(vm, global_cb);
            let cfg: SessionConfig = match serde_json::from_slice(&cfg_bytes) {
                Ok(cfg) => cfg,
                Err(error) => {
                    let payload = serde_json::json!({
                        "level": "error",
                        "message": format!("Invalid session config JSON: {error}")
                    });
                    if let Ok(bytes) = serde_json::to_vec(&payload) {
                        callback.emit_event(ops::RUNTIME_NOTIFY_FAILURE, &bytes);
                    }
                    return Ok(0);
                }
            };
            let inputs = SessionInputs {
                text_only: false,
                voice: cfg.voice.clone(),
                voice_enabled: cfg.voice_enabled,
                mic_enabled: cfg.mic_enabled,
                max_command_chars: cfg.max_command_chars.max(256),
            };
            let judge = cfg
                .api_keys
                .get("google")
                .cloned()
                .filter(|k| !k.trim().is_empty())
                .map(|key| (key, cfg.catalog.decision_model.clone()));
            let bundle = build_jni_host(callback, cfg);
            let judge = judge.map(|(key, model)| {
                Judge::new(key, Arc::clone(&bundle.transport)).with_model(model)
            });
            let handle_id = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
            let session = Arc::new(SessionHandle::start(bundle.host, inputs));
            let entry = Arc::new(SessionEntry {
                session: Arc::clone(&session),
                judge,
                cancel: Cancel::new(),
                hands_generation: bundle.hands_generation,
            });
            if let Ok(mut map) = SESSIONS.lock() {
                map.insert(handle_id, entry);
                Ok(handle_id)
            } else {
                session.stop();
                Ok(0)
            }
        })
        .resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativePushMicAudio<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        handle: jlong,
        pcm16_le: JByteArray<'local>,
    ) {
        env.with_env(|env| -> jni::errors::Result<()> {
            if let Some(session) = get_session(handle)
                && let Ok(bytes) = env.convert_byte_array(pcm16_le)
            {
                let samples = decode_pcm16_le(&bytes);
                session.push_mic_pcm(&samples);
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeSubmitGoal<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        handle: jlong,
        goal_id: jlong,
        text_utf8: JByteArray<'local>,
    ) {
        env.with_env(|env| -> jni::errors::Result<()> {
            if let Some(session) = get_session(handle)
                && let Ok(bytes) = env.convert_byte_array(text_utf8)
                && let Ok(text) = validate_non_empty_utf8(&bytes)
            {
                let goal_id = (goal_id > 0).then_some(goal_id as u64);
                session.submit_goal(goal_id, text);
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeSubmitText<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        handle: jlong,
        text_utf8: JByteArray<'local>,
    ) {
        env.with_env(|env| -> jni::errors::Result<()> {
            if let Some(session) = get_session(handle)
                && let Ok(bytes) = env.convert_byte_array(text_utf8)
                && let Ok(text) = validate_non_empty_utf8(&bytes)
            {
                session.submit_goal(None, text);
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeUserTakeover<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        handle: jlong,
        reason_utf8: JByteArray<'local>,
    ) {
        env.with_env(|env| -> jni::errors::Result<()> {
            if let Some(session) = get_session(handle) {
                let reason = env
                    .convert_byte_array(reason_utf8)
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .map(|raw| decode_stopped(&raw))
                    .unwrap_or(crate::types::Stopped::PressedStop);
                session.user_takeover(reason);
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeSetSwitches<
        'local,
    >(
        _env: EnvUnowned<'local>,
        _class: JClass<'local>,
        handle: jlong,
        voice_on: jboolean,
        ear_on: jboolean,
    ) {
        if let Some(session) = get_session(handle) {
            session.set_switches(voice_on, ear_on);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeStopSession<
        'local,
    >(
        _env: EnvUnowned<'local>,
        _class: JClass<'local>,
        handle: jlong,
    ) {
        let removed = SESSIONS.lock().ok().and_then(|mut map| map.remove(&handle));
        if let Some(entry) = removed {
            entry.cancel.set();
            entry.session.stop();
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeVetResolvedTarget<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        handle: jlong,
        request_json: JByteArray<'local>,
    ) -> JByteArray<'local> {
        env.with_env(|env| -> jni::errors::Result<JByteArray<'local>> {
            let encoded = vet_resolved_target_bytes(env, handle, request_json);
            env.byte_array_from_slice(&encoded)
        })
        .resolve::<LogErrorAndDefault>()
    }

    fn vet_resolved_target_bytes<'local>(
        env: &mut jni::Env<'local>,
        handle: jlong,
        request_json: JByteArray<'local>,
    ) -> Vec<u8> {
        let Some(entry) = get_entry(handle) else {
            return encode_err_coded("session_missing", "session not running");
        };
        let Some(judge) = entry.judge.as_ref() else {
            return encode_err_coded("unavailable", "decision judge unavailable");
        };
        let raw = match env.convert_byte_array(request_json) {
            Ok(bytes) => bytes,
            Err(e) => {
                return encode_err_coded("invalid_request", &format!("request bytes error: {e}"));
            }
        };
        let wire_req: WireVetResolvedTargetRequest = match serde_json::from_slice(&raw) {
            Ok(req) => req,
            Err(e) => {
                return encode_err_coded(
                    "invalid_request",
                    &format!("invalid vet request JSON: {e}"),
                );
            }
        };
        let req = match wire_req.into_vet_request() {
            Ok(req) => req,
            Err(e) => {
                return encode_err_coded(
                    "invalid_request",
                    &format!("invalid vet request payload: {e}"),
                );
            }
        };
        let started_gen = entry.hands_generation.load(Ordering::SeqCst);
        let result = check_resolved_target(judge, &req, || {
            if entry.cancel.is_set()
                || !entry.session.is_running()
                || entry.hands_generation.load(Ordering::SeqCst) != started_gen
            {
                Err(Trouble::Stopped(Stopped::Withdrawn))
            } else {
                Ok(())
            }
        });
        encode_vet_result(result)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeCheckBatchPass<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        handle: jlong,
        request_json: JByteArray<'local>,
    ) -> JByteArray<'local> {
        env.with_env(|env| -> jni::errors::Result<JByteArray<'local>> {
            let encoded = check_batch_pass_bytes(env, handle, request_json);
            env.byte_array_from_slice(&encoded)
        })
        .resolve::<LogErrorAndDefault>()
    }

    fn check_batch_pass_bytes<'local>(
        env: &mut jni::Env<'local>,
        handle: jlong,
        request_json: JByteArray<'local>,
    ) -> Vec<u8> {
        let Some(entry) = get_entry(handle) else {
            return encode_err_coded("session_missing", "session not running");
        };
        let Some(judge) = entry.judge.as_ref() else {
            return encode_err_coded("unavailable", "decision judge unavailable");
        };
        let raw = match env.convert_byte_array(request_json) {
            Ok(bytes) => bytes,
            Err(e) => {
                return encode_err_coded("invalid_request", &format!("request bytes error: {e}"));
            }
        };
        let wire_req: WireBatchPassCheckRequest = match serde_json::from_slice(&raw) {
            Ok(req) => req,
            Err(e) => {
                return encode_err_coded(
                    "invalid_request",
                    &format!("invalid batch pass check JSON: {e}"),
                );
            }
        };
        let (picture, ran, expected, number, label) = match wire_req.into_pass_parts() {
            Ok(parts) => parts,
            Err(e) => {
                return encode_err_coded(
                    "invalid_request",
                    &format!("invalid batch pass check payload: {e}"),
                );
            }
        };
        let started_gen = entry.hands_generation.load(Ordering::SeqCst);
        let outcome = ask_pass(
            judge,
            &picture,
            PassObservation {
                number,
                label: &label,
                ran: &ran,
                expected: &expected,
            },
            || {
                if entry.cancel.is_set()
                    || !entry.session.is_running()
                    || entry.hands_generation.load(Ordering::SeqCst) != started_gen
                {
                    Err(Trouble::Stopped(Stopped::Withdrawn))
                } else {
                    Ok(())
                }
            },
        );
        encode_batch_pass_result(outcome)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeIsRunning<
        'local,
    >(
        _env: EnvUnowned<'local>,
        _class: JClass<'local>,
        handle: jlong,
    ) -> jboolean {
        get_session(handle).is_some_and(|session| session.is_running())
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_screengoated_toolbox_mobile_phonecontrol_core_ControlCoreNative_nativeOnStreamChunk<
        'local,
    >(
        mut env: EnvUnowned<'local>,
        _class: JClass<'local>,
        req_id: jlong,
        delta_utf8: JByteArray<'local>,
    ) {
        env.with_env(|env| -> jni::errors::Result<()> {
            if req_id > 0
                && let Ok(bytes) = env.convert_byte_array(delta_utf8)
                && let Ok(delta) = String::from_utf8(bytes)
            {
                super::host_impl::deliver_stream_chunk(req_id as u64, delta);
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>()
    }
}
