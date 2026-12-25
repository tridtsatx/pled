//! JNI boundary. The AndroidApp owns the activity reference for exactly one android_main run.

use std::sync::Mutex;

use gpui_android::AndroidApp;
use jni::{
    Env, EnvUnowned, JavaVM,
    errors::{Error, ThrowRuntimeExAndDefault},
    jni_sig, jni_str,
    objects::{JByteArray, JObject, JString, JValue},
    strings::JNIStr,
};
use pled_harness_remote_client::IdentityCipher;
use tokio::sync::oneshot;

use crate::pairing::PairIssue;
use crate::phone::{BackendProbe, DaemonLaunchResult, Phone, Prompt, validate_browser_url};

pub(crate) struct AndroidPhone(pub AndroidApp);

// Single in-flight foreground request slot per backend. No Activity or secret is retained here.
static SCAN: Mutex<Option<oneshot::Sender<Option<String>>>> = Mutex::new(None);
static TERMUX_LAUNCH: Mutex<Option<oneshot::Sender<DaemonLaunchResult>>> = Mutex::new(None);
static SHIZUKU_LAUNCH: Mutex<Option<oneshot::Sender<DaemonLaunchResult>>> = Mutex::new(None);

#[unsafe(no_mangle)]
extern "system" fn Java_sh_pled_app_MainActivity_scanResult<'local>(
    mut env: EnvUnowned<'local>,
    _activity: JObject<'local>,
    result: JString<'local>,
) {
    env.with_env(|env| -> Result<(), Error> {
        let pending = SCAN.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(tx) = pending {
            let code = if result.is_null() {
                None
            } else {
                Some(result.try_to_string(env)?)
            };
            let _ = tx.send(code);
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
extern "system" fn Java_sh_pled_app_MainActivity_termuxResult<'local>(
    mut env: EnvUnowned<'local>,
    _activity: JObject<'local>,
    payload: JString<'local>,
) {
    env.with_env(|env| -> Result<(), Error> {
        let pending = TERMUX_LAUNCH
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(tx) = pending {
            let text = if payload.is_null() {
                String::new()
            } else {
                payload.try_to_string(env)?
            };
            let _ = tx.send(DaemonLaunchResult::parse_key_value(&text));
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
extern "system" fn Java_sh_pled_app_MainActivity_shizukuResult<'local>(
    mut env: EnvUnowned<'local>,
    _activity: JObject<'local>,
    payload: JString<'local>,
) {
    env.with_env(|env| -> Result<(), Error> {
        let pending = SHIZUKU_LAUNCH
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(tx) = pending {
            let text = if payload.is_null() {
                String::new()
            } else {
                payload.try_to_string(env)?
            };
            let _ = tx.send(DaemonLaunchResult::parse_key_value(&text));
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>();
}

impl AndroidPhone {
    fn activity<T>(
        &self,
        call: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        JavaVM::singleton()?.attach_current_thread(|env| -> Result<T, Error> {
            let raw = self.0.activity_as_ptr() as jni::sys::jobject;
            // SAFETY: AndroidApp owns this global reference and outlives this borrowed cast.
            let activity = unsafe { env.as_cast_raw::<JObject>(&raw)? };
            call(env, &activity)
        })
    }

    fn crypt(&self, name: &JNIStr, bytes: &[u8]) -> Result<Vec<u8>, String> {
        self.activity(|env, activity| {
            let input = env.byte_array_from_slice(bytes)?;
            let result = env
                .call_method(
                    activity,
                    name,
                    jni_sig!("([B)[B"),
                    &[JValue::Object(&input)],
                )?
                .l()?;
            let output = env.cast_local::<JByteArray>(result)?;
            let bytes = env.convert_byte_array(&output)?;
            output.set_region(env, 0, &vec![0; bytes.len()])?;
            Ok(bytes)
        })
        .map_err(|_| "Android Keystore".to_owned())
    }

    fn text(&self, name: &JNIStr) -> String {
        self.opt_text(name)
            .unwrap_or_else(|| pled_harness_i18n::t!("shell-remote-error-empty-code"))
    }

    fn opt_text(&self, name: &JNIStr) -> Option<String> {
        self.activity(|env, activity| {
            let value = env
                .call_method(activity, name, jni_sig!("()Ljava/lang/String;"), &[])?
                .l()?;
            if value.is_null() {
                return Ok(None);
            }
            env.cast_local::<JString>(value)?
                .try_to_string(env)
                .map(Some)
        })
        .ok()
        .flatten()
    }

    fn flag(&self, name: &JNIStr, value: bool) {
        if self
            .activity(|env, activity| {
                env.call_method(activity, name, jni_sig!("(Z)V"), &[JValue::Bool(value)])?
                    .v()
            })
            .is_err()
        {
            log::warn!("Android notification operation failed");
        }
    }
}

impl IdentityCipher for AndroidPhone {
    fn seal(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        self.crypt(jni_str!("sealIdentity"), bytes)
    }

    fn open(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        self.crypt(jni_str!("openIdentity"), bytes)
    }
}

impl Phone for AndroidPhone {
    fn scan(&self) -> oneshot::Receiver<Option<String>> {
        let (tx, rx) = oneshot::channel();
        *SCAN.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        if self
            .activity(|env, activity| {
                env.call_method(activity, jni_str!("scanPairing"), jni_sig!("()V"), &[])?
                    .v()
            })
            .is_err()
        {
            SCAN.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
        rx
    }

    fn scan_label(&self) -> String {
        self.text(jni_str!("scanLabel"))
    }

    fn pairing_error(&self, issue: PairIssue) -> String {
        self.text(match issue {
            PairIssue::Invalid => jni_str!("invalidCode"),
            PairIssue::Expired => jni_str!("expiredCode"),
            PairIssue::Closed => jni_str!("closedCode"),
            PairIssue::Camera => jni_str!("cameraUnavailable"),
            PairIssue::Storage => jni_str!("storageUnavailable"),
        })
    }

    fn clear_key(&self, remaining_hosts: usize) -> Result<(), String> {
        if remaining_hosts > 0 {
            return Err("shared Keystore key kept while paired hosts remain".to_owned());
        }
        let count = i32::try_from(remaining_hosts).unwrap_or(i32::MAX);
        self.activity(|env, activity| {
            env.call_method(
                activity,
                jni_str!("clearIdentity"),
                jni_sig!("(I)Z"),
                &[JValue::Int(count)],
            )?
            .z()
        })
        .map_err(|_| self.pairing_error(PairIssue::Storage))
        .and_then(|cleared| {
            if cleared {
                Ok(())
            } else {
                Err("shared Keystore key kept while paired hosts remain".to_owned())
            }
        })
    }

    fn monitor(&self, enabled: bool) {
        self.flag(jni_str!("monitorSession"), enabled);
    }

    fn monitoring(&self) -> bool {
        self.activity(|env, activity| {
            env.call_method(activity, jni_str!("monitoring"), jni_sig!("()Z"), &[])?
                .z()
        })
        .unwrap_or(false)
    }

    fn alert(&self, prompt: Prompt) {
        self.flag(jni_str!("alertPrompt"), prompt == Prompt::Question);
    }

    fn probe_backends(&self) -> BackendProbe {
        self.opt_text(jni_str!("probeBackends"))
            .map(|payload| BackendProbe::parse_key_value(&payload))
            .unwrap_or_default()
    }

    fn launch_termux_daemon(
        &self,
        port: u16,
        start_pair: bool,
    ) -> oneshot::Receiver<DaemonLaunchResult> {
        let (tx, rx) = oneshot::channel();
        *TERMUX_LAUNCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        if self
            .activity(|env, activity| {
                env.call_method(
                    activity,
                    jni_str!("launchTermuxDaemon"),
                    jni_sig!("(IZ)V"),
                    &[JValue::Int(i32::from(port)), JValue::Bool(start_pair)],
                )?
                .v()
            })
            .is_err()
        {
            if let Some(tx) = TERMUX_LAUNCH
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                let _ = tx.send(DaemonLaunchResult {
                    ok: false,
                    error: Some("Could not invoke Termux RUN_COMMAND".to_owned()),
                    ..DaemonLaunchResult::default()
                });
            }
        }
        rx
    }

    fn request_termux_permission(&self) {
        let _ = self.activity(|env, activity| {
            env.call_method(
                activity,
                jni_str!("requestTermuxPermission"),
                jni_sig!("()V"),
                &[],
            )?
            .v()
        });
    }

    fn open_termux(&self) -> bool {
        self.activity(|env, activity| {
            env.call_method(activity, jni_str!("openTermux"), jni_sig!("()Z"), &[])?
                .z()
        })
        .unwrap_or(false)
    }

    fn start_shizuku_daemon(&self) -> oneshot::Receiver<DaemonLaunchResult> {
        let (tx, rx) = oneshot::channel();
        *SHIZUKU_LAUNCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        if self
            .activity(|env, activity| {
                env.call_method(
                    activity,
                    jni_str!("startShizukuDaemon"),
                    jni_sig!("()V"),
                    &[],
                )?
                .v()
            })
            .is_err()
        {
            if let Some(tx) = SHIZUKU_LAUNCH
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                let _ = tx.send(DaemonLaunchResult {
                    ok: false,
                    error: Some("Could not start Shizuku UserService".to_owned()),
                    ..DaemonLaunchResult::default()
                });
            }
        }
        rx
    }

    fn open_browser(&self, url: &str) -> bool {
        let Ok(validated) = validate_browser_url(url) else {
            log::warn!("refused non-http(s) browser URL");
            return false;
        };
        self.activity(|env, activity| {
            let arg = env.new_string(validated)?;
            env.call_method(
                activity,
                jni_str!("openBrowser"),
                jni_sig!("(Ljava/lang/String;)Z"),
                &[JValue::Object(&arg)],
            )?
            .z()
        })
        .unwrap_or(false)
    }

    fn pending_deep_link(&self) -> Option<String> {
        self.opt_text(jni_str!("pendingDeepLink"))
    }
}
