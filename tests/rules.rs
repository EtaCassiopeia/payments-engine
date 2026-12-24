//! Compares the rules in `docs/design.md` with the names of the tests. This does not show that a
//! test really checks its rule.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// A letter and a number, such as `R12`.
fn is_id(text: &str) -> bool {
    let number = text.strip_prefix(|letter: char| letter.is_ascii_uppercase());
    number.is_some_and(|n| !n.is_empty() && n.chars().all(|digit| digit.is_ascii_digit()))
}

/// The first cell of every table row that has an ID there.
fn rules() -> BTreeSet<String> {
    let design = fs::read_to_string(repo().join("docs/design.md")).expect("the design exists");
    let first_cells = design.lines().filter_map(|line| line.strip_prefix('|')?.split('|').next());
    first_cells.map(str::trim).filter(|cell| is_id(cell)).map(str::to_string).collect()
}

/// The ID at the start of every test name that has one: `R12` for `r12_overflow_changes_nothing`.
fn tested_ids() -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    add_tested_ids(&repo().join("src"), &mut ids);
    add_tested_ids(&repo().join("tests"), &mut ids);
    ids
}

fn add_tested_ids(folder: &Path, ids: &mut BTreeSet<String>) {
    for entry in fs::read_dir(folder).expect("the folder exists") {
        let path = entry.expect("the folder can be read").path();
        if path.is_dir() {
            add_tested_ids(&path, ids);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            ids.extend(ids_in(&fs::read_to_string(&path).expect("the code can be read")));
        }
    }
}

fn ids_in(code: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    // Only a function after `#[test]` counts, so not one that is commented out.
    let (mut is_test, mut is_ignored) = (false, false);
    for line in code.lines().map(str::trim) {
        if line == "#[test]" {
            is_test = true;
        } else if line.starts_with("#[ignore") {
            is_ignored = true;
        } else if let Some(name) = line.strip_prefix("fn ") {
            let id = name.split('_').next().unwrap_or_default().to_uppercase();
            if is_test && !is_ignored && is_id(&id) {
                ids.insert(id);
            }
            (is_test, is_ignored) = (false, false);
        }
    }
    ids
}

#[test]
fn only_tests_that_run_count() {
    let found = |code| ids_in(code).into_iter().collect::<Vec<_>>();
    assert_eq!(found("#[test]\nfn r1_a() {}\nfn r2_b() {}\n// #[test]\n// fn r3_c() {}"), ["R1"]);
    assert_eq!(found("#[test]\n#[ignore]\nfn r1_a() {}\n#[test]\nfn r2_b() {}"), ["R2"]);
    assert_eq!(found("#[ignore = \"slow\"]\n#[test]\nfn r1_a() {}"), [""; 0]);
}

#[test]
fn every_rule_has_a_test() {
    let (rules, tested) = (rules(), tested_ids());
    let missing: Vec<_> = rules.difference(&tested).collect();
    assert!(missing.is_empty(), "rules without a test: {missing:?}");
}

#[test]
fn every_test_names_a_real_rule() {
    let (rules, tested) = (rules(), tested_ids());
    let unknown: Vec<_> = tested.difference(&rules).collect();
    assert!(unknown.is_empty(), "tests for rules that do not exist: {unknown:?}");
}
