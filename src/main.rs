use graphbusters::{demo_database, explain, matches, Diagnosis};

mod contract_check;
mod web;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("web") => return web::serve().await,
        Some("check") => return contract_check::run(args.collect()),
        _ => {}
    }

    let db = demo_database()?;
    let mut conn = db.connect()?;
    println!("GraphBusters: project assignment example");
    println!("Checking whether project-alpha is linked to task-1 through a contributor");
    match explain(&mut conn, "project-alpha", "task-1")? {
        Diagnosis::Present => println!("The query already returns a result."),
        Diagnosis::Unresolved => println!("Adding one relationship did not make the query match."),
        Diagnosis::Missing {
            verified_contributors,
        } => {
            println!(
                "The query returned no rows. Any one of these links would make it return a result:"
            );
            for contributor in verified_contributors {
                println!("  {contributor} -[:ASSIGNED_TO]-> task-1");
            }
            println!("These links are examples, not confirmed assignments.");
        }
    }
    println!(
        "Query returns a result after rollback: {}",
        matches(&mut conn, "project-alpha", "task-1")?
    );
    Ok(())
}
