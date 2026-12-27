//! libgsbpanel.so: the app's screens (gsb_panel::phone) and the way back into
//! Kotlin. MainActivity calls `PanelHost.attach` before Rune starts, which
//! keeps the class here: a Rust thread could not look it up by name later.
#![cfg(target_os = "android")]

use std::sync::{Arc, OnceLock};

use jni::objects::{JClass, JString, JValue};
use jni::refs::Global;
use jni::{Env, EnvUnowned, JavaVM, jni_sig, jni_str};

static HOST: OnceLock<(JavaVM, Global<JClass<'static>>)> = OnceLock::new();

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_gsb_gateway_PanelHost_attach<'l>(mut env: EnvUnowned<'l>, class: JClass<'l>) {
    env.with_env(|env: &mut Env| -> jni::errors::Result<()> {
        let _ = HOST.set((env.get_java_vm()?, env.new_global_ref(class)?));
        Ok(())
    })
    .resolve::<jni::errors::LogErrorAndDefault>()
}

/// `PanelHost.call(cmd, arg)`; an empty string if anything goes wrong.
fn call(cmd: &str, arg: &str) -> String {
    let Some((vm, class)) = HOST.get() else { return String::new() };
    vm.attach_current_thread(|env| -> jni::errors::Result<String> {
        let (cmd, arg) = (env.new_string(cmd)?, env.new_string(arg)?);
        let out = env.call_static_method(
            class,
            jni_str!("call"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
            &[JValue::Object(&cmd), JValue::Object(&arg)],
        )?;
        let out = env.cast_local::<JString>(out.l()?)?;
        out.try_to_string(env)
    })
    .unwrap_or_default()
}

fn start() { gsb_panel::phone::start(Arc::new(call)) }

rune::android_main!(start);
