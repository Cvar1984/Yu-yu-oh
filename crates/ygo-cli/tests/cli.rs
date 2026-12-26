//! Runs the built `ygo` binary against the ygo-data fixtures.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../ygo-data/tests/fixtures")
}

fn ygo(args: &[&str]) -> Output {
    let f = fixtures();
    Command::new(env!("CARGO_BIN_EXE_ygo"))
        .arg("--rules")
        .arg(f.join("rules.toml"))
        .arg("--data-root")
        .arg(&f)
        .args(args)
        .output()
        .expect("ygo runs")
}

#[test]
fn check_data_summarises_the_pool() {
    let out = ygo(&["check-data"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("cards:   20 loaded"), "{stdout}");
    assert!(stdout.contains("5 limited cards"), "{stdout}");
}

#[test]
fn check_deck_accepts_a_legal_deck() {
    let deck = fixtures().join("decks/legal.json");
    let out = ygo(&["check-deck", deck.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("legal"), "{stdout}");
}

#[test]
fn check_deck_flags_an_illegal_deck_with_exit_code_1() {
    let deck = fixtures().join("decks/illegal.json");
    let out = ygo(&["check-deck", deck.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("7 problem(s)"), "{stdout}");
    assert!(stdout.contains("Pot of Greed"), "{stdout}");
}

#[test]
fn check_deck_honours_the_collection() {
    let deck = fixtures().join("decks/legal.json");
    let coll = fixtures().join("collection.json");
    let out = ygo(&[
        "check-deck",
        deck.to_str().unwrap(),
        "--collection",
        coll.to_str().unwrap(),
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("but the collection has"), "{stdout}");
}

#[test]
fn missing_file_exits_with_code_2() {
    let out = ygo(&["check-deck", "does-not-exist.json"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read"));
}

/// Runs `ygo` against the committed data and config.
fn ygo_real(args: &[&str]) -> Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Command::new(env!("CARGO_BIN_EXE_ygo"))
        .arg("--rules")
        .arg(root.join("config/rules.toml"))
        .arg("--data-root")
        .arg(&root)
        .arg("--network")
        .arg(root.join("data/networks/best.bpk"))
        .args(args)
        .output()
        .expect("ygo runs")
}

#[test]
fn sim_plays_named_bots_and_refuses_unknown_ones() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let deck = root.join("data/decks/owner_exodia_40.json");
    let deck = deck.to_str().unwrap();
    let out = ygo_real(&[
        "sim", deck, deck, "-n", "6", "--bot-a", "network", "--bot-b", "random",
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("games: 6  network vs random"), "{stdout}");

    let out = ygo_real(&[
        "sim",
        deck,
        deck,
        "-n",
        "1",
        "--bot-a",
        "lookahead:beatdown",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("unknown bot `lookahead:beatdown`"),
        "{stderr}"
    );
}

#[test]
fn play_and_sim_refuse_a_deck_over_the_ban_list() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let legal = root.join("data/decks/owner_exodia_40.json");
    // The Exodia deck with its one Raigeki doubled: 41 cards, 2 Raigeki.
    let text = std::fs::read_to_string(&legal).unwrap();
    let illegal_text = text.replace(
        "\"name\": \"Raigeki\",\n   \"count\": 1",
        "\"name\": \"Raigeki\",\n   \"count\": 2",
    );
    assert_ne!(text, illegal_text, "the deck lists Raigeki once");
    let dir = std::env::temp_dir().join(format!("ygo-cli-illegal-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let illegal = dir.join("two_raigeki.json");
    std::fs::write(&illegal, illegal_text).unwrap();
    let (legal, illegal) = (legal.to_str().unwrap(), illegal.to_str().unwrap());

    for args in [
        vec!["sim", illegal, legal, "-n", "1"],
        vec!["sim", legal, illegal, "-n", "1"],
        vec!["play", "--deck", illegal],
        vec!["play", "--deck", legal, "--bot-deck", illegal],
    ] {
        let out = ygo_real(&args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains("is not legal"), "{stderr}");
        assert!(
            stderr.contains("2 copies of Raigeki (12580477); limit is 1"),
            "{stderr}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn build_deck_runs_resumes_refuses_changed_flags_and_reports() {
    let dir = std::env::temp_dir().join(format!("ygo-build-deck-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = dir.join("s.json");
    let state = state.to_str().unwrap();
    let small = [
        "--bot",
        "random",
        "--candidates",
        "3",
        "--race-games",
        "2",
        "--final-games",
        "2",
        "--finalists",
        "2",
        "--look-games",
        "2",
        "--looks",
        "2",
    ];
    let run = |rounds: &str, extra: &[&str]| {
        let mut args = vec![
            "build-deck",
            "--state",
            state,
            "--style",
            "Exodia",
            "--rounds",
            rounds,
        ];
        args.extend_from_slice(extra);
        ygo_real(&args)
    };
    let out = run("1", &small);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("Exodia round 1: 3 candidates"), "{stdout}");
    let out = run("2", &small);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Exodia round 2"), "{stdout}");
    assert!(
        !stdout.contains("round 1"),
        "a resumed run plays on: {stdout}"
    );

    let mut changed = small.to_vec();
    changed[3] = "4";
    let out = run("3", &changed);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("the flags ask for"));

    let mut nope = small.to_vec();
    nope.extend(["--style", "Nope"]);
    let out = run("3", &nope);
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown style \"Nope\""));

    let report = dir.join("out");
    let out = ygo_real(&[
        "build-deck",
        "--state",
        state,
        "--style",
        "Exodia",
        "--bot",
        "random",
        "--report",
        report.to_str().unwrap(),
        "--report-games",
        "24",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let deck: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(report.join("exodia.json")).unwrap())
            .unwrap();
    assert_eq!(deck["for"], "owner");
    let md = std::fs::read_to_string(report.join("exodia.md")).unwrap();
    assert!(
        md.contains("Head to head") && md.contains("| Opening hand of 6 |"),
        "{md}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn gen_decks_writes_legal_seeded_random_decks_and_mutants() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("ygo-gen-decks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let out = |sub: &str| dir.join(sub).to_string_lossy().into_owned();
    for sub in ["a", "b"] {
        let o = ygo_real(&[
            "gen-decks",
            "--out",
            &out(sub),
            "--count",
            "3",
            "--seed",
            "9",
        ]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    let slot3 = root.join("data/decks/owner_slot3_40.json");
    let o = ygo_real(&[
        "gen-decks",
        "--out",
        &out("m"),
        "--count",
        "2",
        "--from",
        &slot3.to_string_lossy(),
        "--swaps",
        "6",
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = ygo_real(&[
        "gen-decks",
        "--out",
        &out("c"),
        "--count",
        "2",
        "--core",
        "4",
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    for file in [
        "c/random-000.json",
        "c/random-001.json",
        "a/random-000.json",
        "a/random-002.json",
        "m/owner_slot3_40-001.json",
    ] {
        let path = dir.join(file);
        let o = ygo_real(&["check-deck", &path.to_string_lossy()]);
        assert!(
            o.status.success(),
            "{file}: {}",
            String::from_utf8_lossy(&o.stdout)
        );
    }
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
    assert_eq!(
        read("a/random-001.json"),
        read("b/random-001.json"),
        "seeded"
    );
    assert_ne!(read("a/random-000.json"), read("a/random-001.json"));
    assert_ne!(read("c/random-000.json"), read("c/random-001.json"));
    std::fs::remove_dir_all(&dir).unwrap();
}
