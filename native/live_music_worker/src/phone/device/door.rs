//! Where the app comes in: `LiveMusicNative` in a process that exists only for the music.

use super::{Stage, fitness, log};
use jni::{
    EnvUnowned,
    errors::LogErrorAndDefault,
    objects::{JObject, JString},
    sys::{jint, jstring},
};
use std::{
    fs::File,
    os::fd::{FromRawFd as _, OwnedFd},
    path::{Path, PathBuf},
    ptr,
};

/// `fun run(folder: String, commands: Int, events: Int)`. It owns both descriptors, plays
/// until the other end of `commands` closes, and ends the process if the engine fails.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_screengoated_toolbox_mobile_service_dj_LiveMusicNative_run<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
    folder: JString<'a>,
    commands: jint,
    events: jint,
) {
    // SAFETY: the app gives both descriptors away with this call.
    let [commands, events] =
        [commands, events].map(|end| File::from(unsafe { OwnedFd::from_raw_fd(end) }));
    let folder = env
        .with_env(|env| -> jni::errors::Result<PathBuf> { Ok(folder.try_to_string(env)?.into()) })
        .resolve::<LogErrorAndDefault>();
    crate::perform(move || Stage::at(&folder), commands, events);
}

/// `fun fits(folder: String): String?` takes about a second and needs only the libraries.
/// It returns why this phone cannot play, or null.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_screengoated_toolbox_mobile_service_dj_LiveMusicNative_fits<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
    folder: JString<'a>,
) -> jstring {
    env.with_env(|env| -> jni::errors::Result<jstring> {
        let folder = folder.try_to_string(env)?;
        let Err(reason) = fitness::check(Path::new(&folder)) else {
            return Ok(ptr::null_mut());
        };
        let reason = format!("{reason:#}");
        log(&reason);
        Ok(env.new_string(reason)?.into_raw())
    })
    .resolve::<LogErrorAndDefault>()
}
