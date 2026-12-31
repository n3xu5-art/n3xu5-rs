//! n3xu5 installs without swarm (`docs/design/SWARM.md` §16.1), and here is the proof: its program does not have the word.
//! `scripts/tree-check.sh` looks at its libraries.

#[test]
fn the_app_has_nothing_of_swarm() {
    let mut program = std::fs::read(env!("CARGO_BIN_EXE_n3xu5-app")).unwrap();
    program.make_ascii_lowercase();
    let has = |word: &str| program.windows(word.len()).any(|w| w == word.as_bytes());
    assert!(has("addon.json"), "this must find a word that is there");
    assert!(!has("swarm"));
}
