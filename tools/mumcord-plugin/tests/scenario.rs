//! `mumcord-plugin test` and `preview` with the real CLI and runtime, using a tiny hand-written
//! plugin (no wasm toolchain needed): it sends a peer message "hi" of kind 7 for every event.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PLUGIN: &str = r#"
(module
  (import "mumcord:plugin/peers@1.0.0" "send"
    (func $send (param i32 i32 i32 i32 i32 i32)))
  (memory (export "memory") 1)
  (global $heap (mut i32) (i32.const 4096))
  (data (i32.const 40) "hi")
  (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
    (local $p i32)
    (local.set $p (i32.and (i32.add (global.get $heap) (i32.sub (local.get 2) (i32.const 1)))
      (i32.sub (i32.const 0) (local.get 2))))
    (global.set $heap (i32.add (local.get $p) (local.get 3)))
    (local.get $p))
  (func (export "start") (param i32 i32 i32 i32 i32) (result i32)
    (i32.store8 (i32.const 64) (i32.const 0))
    (i32.const 64))
  (func (export "on-event") (param i32)
    (call $send (i32.const 0) (i32.const 0) (i32.const 7) (i32.const 40) (i32.const 2)
      (i32.const 100)))
  (func (export "stop"))
)"#;

fn plugin_dir(root: &Path) -> PathBuf {
    let manifest = r#"{"manifest":1,"id":"pinger","name":"Pinger","version":"1.0.0","api":"^1.0",
        "authors":["Tests"],"description":"Pings","categories":["tools"],"license":"MIT",
        "permissions":{"required":["peers.messages"]}}"#;
    build_plugin(root, "pinger", PLUGIN, manifest)
}

fn build_plugin(root: &Path, folder: &str, wat_source: &str, manifest: &str) -> PathBuf {
    let mut module = wat::parse_str(wat_source).expect("valid WAT");
    let mut resolve = wit_parser::Resolve::default();
    let (package, _) = resolve
        .push_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/plugins/wit/1.0.0"))
        .expect("WIT parses");
    let world = resolve
        .select_world(&[package], Some("plugin"))
        .expect("world exists");
    wit_component::embed_component_metadata(
        &mut module,
        &resolve,
        world,
        wit_component::StringEncoding::UTF8,
        false,
    )
    .expect("metadata embeds");
    let component = wit_component::ComponentEncoder::default()
        .validate(true)
        .module(&module)
        .expect("module is accepted")
        .encode()
        .expect("component encodes");

    let dir = root.join(folder);
    std::fs::create_dir_all(dir.join("i18n")).expect("mkdir");
    std::fs::write(dir.join("manifest.json"), manifest).expect("write manifest");
    std::fs::write(dir.join("plugin.wasm"), component).expect("write wasm");
    std::fs::write(dir.join("i18n/en.json"), "{}").expect("write i18n");
    dir
}

fn cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumcord-plugin"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("the CLI runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn passing_and_failing_scenarios() {
    let work = tempfile::tempdir().expect("temp dir");
    let plugin = plugin_dir(work.path());
    let plugin = plugin.to_str().expect("utf-8");
    std::fs::write(
        work.path().join("pass.yaml"),
        "name: pings\npeers: [{session: 2, name: Bob}]\nsteps:\n\
         \x20 - event: {joined: 2}\n\
         \x20 - expect: {message: {to: channel, kind: 7, text: hi}}\n",
    )
    .expect("write");
    std::fs::write(
        work.path().join("fail.yaml"),
        "name: wrong kind\npeers: [{session: 2, name: Bob}]\nsteps:\n\
         \x20 - expect: {message: {kind: 8}}\n",
    )
    .expect("write");

    let passed = cli(work.path(), &["test", plugin, "pass.yaml"]);
    assert!(passed.status.success(), "{}", stdout(&passed));
    assert!(stdout(&passed).contains("ok   pings"));

    let failed = cli(work.path(), &["test", plugin, "pass.yaml", "fail.yaml"]);
    assert!(!failed.status.success());
    let out = stdout(&failed);
    assert!(out.contains("ok   pings"), "{out}");
    assert!(out.contains("FAIL wrong kind"), "{out}");
    assert!(
        out.contains("kind 7, payload 6869"),
        "the diff lists what came: {out}"
    );
}

#[test]
fn without_anyone_in_the_channel_nothing_is_sent() {
    let work = tempfile::tempdir().expect("temp dir");
    let plugin = plugin_dir(work.path());
    std::fs::write(
        work.path().join("alone.yaml"),
        "steps:\n  - event: {language: de}\n  - expect: nothing\n",
    )
    .expect("write");
    let output = cli(
        work.path(),
        &["test", plugin.to_str().expect("utf-8"), "alone.yaml"],
    );
    assert!(output.status.success(), "{}", stdout(&output));
}

#[test]
fn preview_refuses_a_plugin_without_ui() {
    let work = tempfile::tempdir().expect("temp dir");
    let plugin = plugin_dir(work.path());
    let output = cli(work.path(), &["preview", plugin.to_str().expect("utf-8")]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("shows no UI"));
}

/// Hides a trigger line, replaces a matched line by card "card-1" and tries a token it was
/// never given. Kind 5 / 6 says live / replay, 9 that the foreign token was refused, 7 that
/// `chat.current-message` was set outside a chat event.
const CARDS: &str = r#"
(module
  (import "mumcord:plugin/peers@1.0.0" "send" (func $send (param i32 i32 i32 i32 i32 i32)))
  (import "mumcord:plugin/chat@1.0.0" "current-message" (func $current (param i32)))
  (import "mumcord:plugin/chat@1.0.0" "is-replay" (func $replay (result i32)))
  (import "mumcord:plugin/chat@1.0.0" "hide" (func $hide (param i64 i32)))
  (import "mumcord:plugin/chat@1.0.0" "replace" (func $replace (param i64 i32 i32 i32)))
  (memory (export "memory") 1)
  (global $heap (mut i32) (i32.const 4096))
  (data (i32.const 40) "hi")
  (data (i32.const 48) "card-1")
  (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
    (local $p i32)
    (local.set $p (i32.and
      (i32.add (global.get $heap) (i32.sub (local.get 2) (i32.const 1)))
      (i32.sub (i32.const 0) (local.get 2))))
    (global.set $heap (i32.add (local.get $p) (local.get 3)))
    (local.get $p))
  (func (export "start") (param i32 i32 i32 i32 i32) (result i32)
    (i32.store8 (i32.const 64) (i32.const 0))
    (i32.const 64))
  (func (export "on-event") (param $event i32)
    (local $tag i32)
    (local.set $tag (i32.load8_u (local.get $event)))
    (call $current (i32.const 256))
    (if (i32.eq (local.get $tag) (i32.const 1))
      (then
        (if (i32.eq (i32.load8_u (i32.const 256)) (i32.const 1))
          (then (call $send (i32.const 0) (i32.const 0) (i32.const 7)
            (i32.const 40) (i32.const 2) (i32.const 100))))))
    (if (i32.eq (local.get $tag) (i32.const 19))
      (then (call $hide (i64.load (i32.const 264)) (i32.const 288))))
    (if (i32.eq (local.get $tag) (i32.const 20))
      (then
        (call $replace (i64.load (i32.const 264)) (i32.const 48) (i32.const 6) (i32.const 288))
        (call $send (i32.const 0) (i32.const 0)
          (i32.add (i32.const 5) (call $replay))
          (i32.const 40) (i32.const 2) (i32.const 100))
        (call $hide (i64.add (i64.load (i32.const 264)) (i64.const 1)) (i32.const 288))
        (if (i32.eq (i32.load8_u (i32.const 288)) (i32.const 1))
          (then (call $send (i32.const 0) (i32.const 0) (i32.const 9)
            (i32.const 40) (i32.const 2) (i32.const 100)))))))
  (func (export "stop"))
)"#;

/// Own-line replay: pattern index 255, only with `chat.send`; without it the step is refused.
#[test]
fn own_lines_replay_only_with_chat_send() {
    let work = tempfile::tempdir().expect("temp dir");
    let manifest = |permissions: &str| {
        format!(
            r#"{{"manifest":1,"id":"cards","name":"Cards","version":"1.0.0","api":"^1.0",
            "authors":["Tests"],"description":"Cards","categories":["tools"],"license":"MIT",
            "permissions":{{"required":[{permissions}]}},"triggers":["!poll"]}}"#
        )
    };
    let base = r#""peers.messages","chat.triggers","ui.chat-card""#;
    let with = build_plugin(
        work.path(),
        "with",
        CARDS,
        &manifest(&format!(r#"{base},"chat.send""#)),
    );
    let without = build_plugin(work.path(), "without", CARDS, &manifest(base));
    std::fs::write(
        work.path().join("own.yaml"),
        "name: own\npeers: [{session: 2, name: Bob}]\nsteps:\n\
         \x20 - event: {joined: 2}\n\
         \x20 - expect: nothing\n\
         \x20 - event: {chat-match: {own: true, text: '[Cards] hi', message: 4, replay: true}}\n\
         \x20 - expect: {replaced: {message: 4, card: card-1}}\n\
         \x20 - expect: {message: {kind: 6}}\n",
    )
    .expect("write");

    let passed = cli(
        work.path(),
        &["test", with.to_str().expect("utf-8"), "own.yaml"],
    );
    assert!(passed.status.success(), "{}", stdout(&passed));
    let refused = cli(
        work.path(),
        &["test", without.to_str().expect("utf-8"), "own.yaml"],
    );
    assert!(!refused.status.success());
    assert!(
        stdout(&refused).contains("chat.send"),
        "the error names the permission: {}",
        stdout(&refused)
    );
}

#[test]
fn chat_tokens_replace_and_hide_messages() {
    let work = tempfile::tempdir().expect("temp dir");
    let manifest = r#"{"manifest":1,"id":"cards","name":"Cards","version":"1.0.0","api":"^1.0",
        "authors":["Tests"],"description":"Cards","categories":["tools"],"license":"MIT",
        "permissions":{"required":["peers.messages","chat.patterns","chat.triggers","ui.chat-card"]},
        "triggers":["!poll"],"chat_patterns":[{"pattern":"^\\[","description":"Fits"}]}"#;
    let plugin = build_plugin(work.path(), "cards", CARDS, manifest);
    let plugin = plugin.to_str().expect("utf-8");
    std::fs::write(
        work.path().join("cards.yaml"),
        "name: cards\npeers: [{session: 2, name: Bob}]\nsteps:\n\
         \x20 - event: {joined: 2}\n\
         \x20 - expect: nothing\n\
         \x20 - event: {chat-trigger: {sender: 2, trigger: '!poll', args: '2'}}\n\
         \x20 - expect: {hidden: {message: 1}}\n\
         \x20 - event: {chat-match: {sender: 2, text: '[Rifter]'}}\n\
         \x20 - expect: {replaced: {message: 2, card: card-1}}\n\
         \x20 - expect: {message: {kind: 5}}\n\
         \x20 - expect: {message: {kind: 9}}\n\
         \x20 - event: {chat-match: {sender: 2, text: '[Rifter]', message: 7, replay: true}}\n\
         \x20 - expect: {replaced: {message: 7}}\n\
         \x20 - expect: {message: {kind: 6}}\n\
         \x20 - expect: {message: {kind: 9}}\n\
         \x20 - expect: nothing\n",
    )
    .expect("write");
    std::fs::write(
        work.path().join("wrong.yaml"),
        "name: wrong message\npeers: [{session: 2, name: Bob}]\nsteps:\n\
         \x20 - event: {chat-trigger: {sender: 2, trigger: '!poll'}}\n\
         \x20 - expect: {hidden: {message: 3}}\n",
    )
    .expect("write");

    let passed = cli(work.path(), &["test", plugin, "cards.yaml"]);
    assert!(passed.status.success(), "{}", stdout(&passed));
    let failed = cli(work.path(), &["test", plugin, "wrong.yaml"]);
    assert!(!failed.status.success());
    assert!(
        stdout(&failed).contains("message 1 hidden"),
        "the diff names the hidden message: {}",
        stdout(&failed)
    );
}

#[test]
fn every_event_kind_reaches_the_plugin() {
    let work = tempfile::tempdir().expect("temp dir");
    let plugin = plugin_dir(work.path());
    std::fs::write(
        work.path().join("events.yaml"),
        "name: events\ntheme: dark\ngrant: [peers.messages]\nme: {session: 1, name: Alice}\n\
         peers:\n  - {session: 2, name: Bob, bot: {name: mumbot, modules: [music]}}\n\
         \x20 - {session: 3, name: Carol, anonymous: true}\n\
         steps:\n\
         \x20 - event: {joined: 2}\n\
         \x20 - event: {peer-ready: 2}\n\
         \x20 - event: {peer-message: {from: 2, kind: 3, text: hello, direct: true}}\n\
         \x20 - event: {peer-message: {from: 3, kind: 4, hex: '01 02'}}\n\
         \x20 - event: {talking: {session: 2, talking: true}}\n\
         \x20 - event: {screen-share-started: 2}\n\
         \x20 - event: {chat-activity: 2}\n\
         \x20 - event: {mentioned: 2}\n\
         \x20 - event: {profile-card-opened: 2}\n\
         \x20 - event: {user-menu-requested: 2}\n\
         \x20 - event: {panel-visibility: hidden}\n\
         \x20 - event: {panel-visibility: inline}\n\
         \x20 - event: {panel-visibility: expanded}\n\
         \x20 - event: {dialog-closed}\n\
         \x20 - event: {language: de}\n\
         \x20 - event: {self-changed: {muted: true, deafened: true, dnd: true, channel: Lobby}}\n\
         \x20 - event: {self-changed: {}}\n\
         \x20 - event: {ui-action: {action: go}}\n\
         \x20 - event: {ui-action: {action: go, value: true}}\n\
         \x20 - event: {ui-action: {action: go, value: 3, slot: settings}}\n\
         \x20 - event: {ui-action: {action: go, value: text, command: true}}\n\
         \x20 - event: {ui-action: {action: go, value: {from: 1, to: 2}}}\n\
         \x20 - event: {left: 2}\n\
         \x20 - wait: 10\n\
         \x20 - expect: {message: {to: channel, kind: 7, text: hi}}\n",
    )
    .expect("write");
    let output = cli(
        work.path(),
        &["test", plugin.to_str().expect("utf-8"), "events.yaml"],
    );
    assert!(output.status.success(), "{}", stdout(&output));
    assert!(stdout(&output).contains("ok   events"));
}

#[test]
fn broken_scenario_steps_say_what_is_wrong() {
    let work = tempfile::tempdir().expect("temp dir");
    let plugin = plugin_dir(work.path());
    let plugin = plugin.to_str().expect("utf-8");
    let cases = [
        (
            "unknown peer",
            "- event: {joined: 9}",
            "session 9 is not in the scenario",
        ),
        (
            "undeclared trigger",
            "- event: {chat-trigger: {sender: 1, trigger: '!x'}}",
            "does not declare the trigger",
        ),
        (
            "no pattern",
            "- event: {chat-match: {sender: 1, text: hello}}",
            "matches none of the manifest's chat patterns",
        ),
        (
            "both payloads",
            "- event: {peer-message: {from: 1, kind: 1, text: a, hex: '00'}}",
            "either text or hex",
        ),
        (
            "odd hex",
            "- event: {peer-message: {from: 1, kind: 1, hex: '0'}}",
            "odd length",
        ),
        (
            "bad hex",
            "- event: {peer-message: {from: 1, kind: 1, hex: 'zz'}}",
            "bad hex",
        ),
        (
            "copy without a tree",
            "- copy: {label: Copy}",
            "the plugin has no tree in",
        ),
        (
            "nothing expected",
            "- event: {language: de}\n  - expect: nothing",
            "expected no output, got message",
        ),
        (
            "no panel output",
            "- expect: {tree: {slot: panel}}",
            "no matching output within 1s; got:",
        ),
        (
            "other output",
            "- event: {language: de}\n  - expect: {chat: {text: x}}",
            "got:\n       message to Target::Channel",
        ),
        (
            "no log line",
            "- expect: {log: {contains: boom}}",
            "no log line contains",
        ),
    ];
    for (n, (name, steps, _)) in cases.iter().enumerate() {
        std::fs::write(
            work.path().join(format!("case{n}.yaml")),
            format!("name: {name}\npeers: [{{session: 2, name: Bob}}]\nsteps:\n  {steps}\n"),
        )
        .expect("write");
    }
    let files: Vec<String> = (0..cases.len()).map(|n| format!("case{n}.yaml")).collect();
    let mut args = vec!["test", plugin];
    args.extend(files.iter().map(String::as_str));
    let output = cli(work.path(), &args);
    assert!(!output.status.success());
    let out = stdout(&output);
    for (name, _, expected) in cases {
        let block = out
            .split("FAIL ")
            .find(|b| b.starts_with(name))
            .unwrap_or_else(|| panic!("{name} did not fail: {out}"));
        assert!(block.contains(expected), "{name}: {block}");
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let all = cases.len();
    assert!(
        error.contains(&format!("{all} of {all} scenarios failed")),
        "{error}"
    );
}

#[test]
fn unreadable_and_invalid_scenarios_and_plugins_are_reported() {
    let work = tempfile::tempdir().expect("temp dir");
    let plugin = plugin_dir(work.path());
    let plugin = plugin.to_str().expect("utf-8");
    std::fs::write(work.path().join("bad.yaml"), "steps: [oops").expect("write");
    let error = |args: &[&str]| {
        let output = cli(work.path(), args);
        assert!(!output.status.success());
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    assert!(error(&["test", plugin, "missing.yaml"]).contains("could not read"));
    assert!(error(&["test", plugin, "bad.yaml"]).contains("bad.yaml is invalid"));
    assert!(error(&["test", "nowhere", "bad.yaml"]).contains("could not read nowhere"));
    assert!(error(&["preview", "nowhere"]).starts_with("error: could not read"));
}

#[test]
fn author_commands_report_their_errors_and_scaffold_a_project() {
    let work = tempfile::tempdir().expect("temp dir");
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/plugin-sdk");
    let created = cli(
        work.path(),
        &[
            "new",
            "wave-demo",
            "--sdk-path",
            sdk.to_str().expect("utf-8"),
        ],
    );
    assert!(created.status.success(), "{}", stdout(&created));
    assert!(work.path().join("wave-demo/manifest.json").exists());
    assert!(work.path().join("wave-demo/Cargo.toml").exists());

    let keys = cli(
        work.path(),
        &["keygen", "--name", "author", "--unencrypted"],
    );
    assert!(keys.status.success());
    std::fs::write(work.path().join("data.bin"), b"data").expect("write");
    let signed = cli(work.path(), &["sign", "data.bin", "--key", "author.key"]);
    assert!(signed.status.success());
    assert!(work.path().join("data.bin.minisig").exists());

    let failed = |args: &[&str]| {
        let output = cli(work.path(), args);
        assert!(!output.status.success(), "{args:?}");
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    assert!(failed(&["check", "none.mcplugin"]).starts_with("error: could not read"));
    assert!(failed(&["build", "no-such-folder"]).contains("is not a folder"));
    assert!(failed(&["sign", "none.bin", "--key", "author.key"]).starts_with("error:"));
}
