use graphbusters::change_review::{review, tested_restorations, ContractStatus, ReviewRequest};
use serde::de::DeserializeOwned;
use std::{error::Error, ffi::OsString, fs, path::Path};

pub fn run(args: Vec<OsString>) -> Result<(), Box<dyn Error>> {
    let [before, after, contracts] = args.as_slice() else {
        return Err("Usage: graphbusters check BEFORE.json AFTER.json CONTRACTS.json".into());
    };
    let request = ReviewRequest {
        before: read_json(Path::new(before))?,
        after: read_json(Path::new(after))?,
        contracts: read_json(Path::new(contracts))?,
    };
    let report = review(&request)?;
    let count = report.summary;
    println!(
        "{} regressed, {} recovered, {} still passing, {} still failing.",
        count.regressed_contracts,
        count.recovered_contracts,
        count.passing_contracts,
        count.failing_contracts
    );

    for (contract, result) in request.contracts.iter().zip(report.contracts) {
        let status = match result.status {
            ContractStatus::Regressed => "REGRESSED",
            ContractStatus::Recovered => "RECOVERED",
            ContractStatus::Passing => "PASSING",
            ContractStatus::Failing => "FAILING",
        };
        println!(
            "{status}: {} ({})",
            inline(&result.name),
            inline(&result.id)
        );
        if result.status == ContractStatus::Regressed {
            let fixes = tested_restorations(&request.after, contract, &report.edges.removed)?;
            if fixes.is_empty() {
                println!("  No single removed relationship restores this path.");
            }
            for edge in fixes {
                println!(
                    "  Tested restoration: {} -[:{}]-> {} (not applied)",
                    inline(&edge.from),
                    inline(&edge.kind),
                    inline(&edge.to)
                );
            }
        }
    }
    Ok(())
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, Box<dyn Error>> {
    let bytes = fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|err| format!("{}: {err}", path.display()).into())
}

fn inline(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
