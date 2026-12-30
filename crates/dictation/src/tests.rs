//! The whole feature against a test host. Nothing here opens a microphone or the network.
use super::*;
use crate::models::tests::temp;
use niwcast_feature::testing::TestHost;

fn feature(name: &str, settings: Value) -> (Dictation, Arc<TestHost>) {
    let mut all = settings::defaults();
    for (key, value) in settings.as_object().unwrap() {
        all[key] = value.clone();
    }
    let host = TestHost::new(temp(name), all);
    (Dictation::new(host.clone(), "/nonexistent/helper".into(), None), host)
}

#[test]
fn it_is_off_until_asked_and_leads_to_the_setup() {
    let (d, host) = feature("off", json!({}));
    assert_eq!(d.run("dictate", "open", "").unwrap(), Outcome::View("models".into()));
    assert!(d.call("listen", Value::Null).unwrap_err().contains("Turn on"));
    d.call("setEnabled", json!({ "on": true })).unwrap();
    assert_eq!(host.settings()["enabled"], true);
    assert!(d.call("listen", Value::Null).unwrap_err().contains("Download"));
    assert_eq!(d.run("dictate", "open", "").unwrap(), Outcome::View("models".into()));
    let calls = host.calls.lock().unwrap().clone();
    assert!(!calls.iter().any(|c| c.starts_with("open_window")), "{calls:?}");
    d.stop();
}

#[test]
fn choosing_a_model_sets_the_engine_too() {
    let (d, host) = feature("choose", json!({}));
    d.call("choose", json!({ "id": "qwen-0.6b" })).unwrap();
    assert_eq!((host.settings()["engine"].clone(), host.settings()["model"].clone()), (json!("qwen"), json!("qwen-0.6b")));
    let models = d.call("models", Value::Null).unwrap();
    assert_eq!(models["models"].as_array().unwrap().iter().filter(|m| m["chosen"] == true).count(), 1);
    for bad in [Value::Null, json!({ "id": "../.." }), json!({ "id": 5 }), json!([])] {
        assert!(d.call("download", bad.clone()).is_err() && d.call("remove", bad).is_err());
    }
    assert!(d.call("nope", Value::Null).is_err() && d.run("nope", "open", "").is_err());
}

#[test]
fn the_plain_list_offers_what_each_model_needs() {
    let (d, host) = feature("rows", json!({}));
    let rows = d.rows("models", "").unwrap();
    assert_eq!(rows.iter().map(|r| r.actions[0].id.as_str()).collect::<Vec<_>>(), ["download"; 3]);
    assert_eq!(rows[0].accessory, "183 MB");
    assert_eq!(d.rows("models", "QWEN").unwrap().len(), 1);
    drop(host);
}

#[test]
fn a_failed_download_is_reported_and_can_be_repeated() {
    let (d, host) = feature("download", json!({}));
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    for _ in 0..2 {
        d.app.start_download(&MODELS[0], format!("http://{closed}/")).unwrap();
        let started = Instant::now();
        while lock(&d.app.download).is_some() {
            assert!(started.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(5));
        }
    }
    let toasts = || host.calls.lock().unwrap().iter().filter(|c| c.contains("toast: The model could not be")).count();
    let started = Instant::now();
    while toasts() < 2 {
        assert!(started.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(5));
    }
}

/// Real speech, the real helper and a real model. Set NIWCAST_DICTATION_HELPER to the helper program and
/// NIWCAST_DICTATION_MODELS to a folder with `redux`, `ultra` or `qwen-0.6b` in it, each with a `test.wav`.
#[test]
#[ignore = "needs the helper and a downloaded model"]
fn real_speech_becomes_text() {
    let env = |name| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")));
    let models = env("NIWCAST_DICTATION_MODELS");
    for model in MODELS.iter().filter(|m| m.installed(&models)) {
        let host = TestHost::new(temp(model.id), {
            let mut s = settings::defaults();
            s["enabled"] = json!(true);
            choose(&mut s, model);
            s
        });
        std::fs::remove_dir_all(host.dir.join("models")).ok();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&models, host.dir.join("models")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&models, host.dir.join("models")).unwrap();
        let wav = model.directory(&models).join("test.wav");
        let (samples, rate, _) = audio::read_wav(&std::fs::read(&wav).unwrap()).unwrap();
        let length = Duration::from_secs_f32(samples.len() as f32 / rate as f32 * 1.1 + 0.3);
        let d = Arc::new(Dictation::new(host.clone(), env("NIWCAST_DICTATION_HELPER"), Some(wav)));
        let speaker = d.clone();
        let waiting = thread::spawn(move || speaker.call("listen", Value::Null));
        thread::sleep(length);
        d.call("finish", Value::Null).unwrap();
        let text = waiting.join().unwrap().unwrap();
        println!("{}: {text}", model.name());
        println!("{}", host.calls.lock().unwrap().iter().filter(|c| c.starts_with("log")).cloned().collect::<String>());
        assert!(text.as_str().unwrap().split_whitespace().count() >= 5);
        assert_eq!(d.app.speech.loaded(), Some(model.id));
        d.stop();
        assert_eq!(d.app.speech.loaded(), None);
    }
}
