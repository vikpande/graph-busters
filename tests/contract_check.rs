use std::process::Command;

const BEFORE: &str = "sample-data/graph-before.json";
const AFTER: &str = "sample-data/graph-after.json";
const CONTRACTS: &str = "sample-data/graph-contracts.json";

#[test]
fn reports_a_tested_restoration_without_changing_snapshots() {
    let before = std::fs::read(BEFORE).unwrap();
    let after = std::fs::read(AFTER).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_graphbusters"))
        .args(["check", BEFORE, AFTER, CONTRACTS])
        .output()
        .unwrap();

    assert!(output.status.success());
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(report.contains("1 regressed, 1 recovered, 1 still passing, 0 still failing."));
    assert!(report
        .contains("Tested restoration: svc-checkout -[:HAS_ON_CALL]-> eng-morgan (not applied)"));
    assert_eq!(report.matches("Tested restoration:").count(), 1);
    assert_eq!(std::fs::read(BEFORE).unwrap(), before);
    assert_eq!(std::fs::read(AFTER).unwrap(), after);
}

#[test]
fn reports_invalid_inputs_as_errors() {
    let output = Command::new(env!("CARGO_BIN_EXE_graphbusters"))
        .args(["check", BEFORE, AFTER, AFTER])
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr).unwrap().contains(AFTER));
}
