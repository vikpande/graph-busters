pub mod change_review;
pub mod imported_graph;

use relate::{Connection, Database, Value};
use std::collections::BTreeMap;

pub const SEED: &str = "CREATE (p:Project {id: 'project-alpha'}),
    (c:Contributor {id: 'contributor-a'}), (t:Task {id: 'task-1'}),
    (p)-[:HAS_CONTRIBUTOR]->(c)";
const EXPECTED: &str = "MATCH (p:Project {id: $project})-[:HAS_CONTRIBUTOR]->
    (:Contributor)-[:ASSIGNED_TO]->(t:Task {id: $task}) RETURN t.id";
const CANDIDATES: &str = "MATCH (p:Project {id: $project})-[:HAS_CONTRIBUTOR]->
    (c:Contributor), (t:Task {id: $task}) RETURN DISTINCT c.id";
const PATCH: &str = "MATCH (p:Project {id: $project})-[:HAS_CONTRIBUTOR]->
    (c:Contributor {id: $contributor}), (t:Task {id: $task})
    CREATE (c)-[:ASSIGNED_TO]->(t)";
const CONTRIBUTOR_TASKS: &str = "MATCH (c:Contributor {id: $contributor})-[:ASSIGNED_TO]->
    (t:Task) RETURN DISTINCT t.id";
const SEED_WITHOUT_PROJECT_CONTRIBUTOR: &str = "CREATE
    (p:Project {id: 'project-alpha'}),
    (c:Contributor {id: 'contributor-a'}),
    (t:Task {id: 'task-1'})";
const SEED_WITH_MULTIPLE_CONTRIBUTORS: &str = "CREATE
    (p:Project {id: 'project-alpha'}),
    (a:Contributor {id: 'contributor-a'}),
    (b:Contributor {id: 'contributor-b'}),
    (t:Task {id: 'task-1'}),
    (p)-[:HAS_CONTRIBUTOR]->(a),
    (p)-[:HAS_CONTRIBUTOR]->(b)";
const SEED_WITH_GUARDRAIL_CANDIDATES: &str = "CREATE
    (p:Project {id: 'project-alpha'}),
    (a:Contributor {id: 'contributor-a'}),
    (b:Contributor {id: 'contributor-b'}),
    (target:Task {id: 'task-1'}),
    (existing:Task {id: 'task-2'}),
    (p)-[:HAS_CONTRIBUTOR]->(a),
    (p)-[:HAS_CONTRIBUTOR]->(b),
    (a)-[:ASSIGNED_TO]->(existing)";

#[derive(Debug, PartialEq, Eq)]
pub enum Diagnosis {
    Present,
    Missing { verified_contributors: Vec<String> },
    Unresolved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoScenario {
    MissingAssignment,
    AssignmentPresent,
    NoProjectContributor,
    MultipleCandidates,
    GuardrailCandidates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairGuardrail {
    OneAssignedTaskPerContributor,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RepairAssessment {
    pub contributor: String,
    pub satisfies_query: bool,
    pub guardrail_violations: Vec<String>,
    pub edit_cost: usize,
}

/// The demo uses an isolated in-memory graph, never a production store.
pub fn demo_database() -> relate::Result<Database> {
    demo_database_for(DemoScenario::MissingAssignment)
}

pub fn demo_database_for(scenario: DemoScenario) -> relate::Result<Database> {
    let db = Database::open(":memory:")?;
    let mut conn = db.connect()?;
    match scenario {
        DemoScenario::MissingAssignment => {
            conn.query(SEED)?;
        }
        DemoScenario::AssignmentPresent => {
            conn.query(SEED)?;
            conn.query("MATCH (c:Contributor), (t:Task) CREATE (c)-[:ASSIGNED_TO]->(t)")?;
        }
        DemoScenario::NoProjectContributor => {
            conn.query(SEED_WITHOUT_PROJECT_CONTRIBUTOR)?;
        }
        DemoScenario::MultipleCandidates => {
            conn.query(SEED_WITH_MULTIPLE_CONTRIBUTORS)?;
        }
        DemoScenario::GuardrailCandidates => {
            conn.query(SEED_WITH_GUARDRAIL_CANDIDATES)?;
        }
    }
    Ok(db)
}

fn parameters(project: &str, task: &str) -> BTreeMap<String, Value> {
    BTreeMap::from([
        ("project".into(), Value::String(project.into())),
        ("task".into(), Value::String(task.into())),
    ])
}

pub fn matches(conn: &mut Connection, project: &str, task: &str) -> relate::Result<bool> {
    Ok(!conn
        .query_with_params(EXPECTED, parameters(project, task))?
        .rows
        .is_empty())
}

/// Try one missing edge at a time. Never commit a hypothetical change.
/// Requires a connection with no active transaction and unique string IDs.
pub fn explain(conn: &mut Connection, project: &str, task: &str) -> relate::Result<Diagnosis> {
    if matches(conn, project, task)? {
        return Ok(Diagnosis::Present);
    }
    let assessments = assess_repairs(conn, project, task, &[])?;
    let mut verified_contributors: Vec<String> = assessments
        .into_iter()
        .filter(|assessment| assessment.satisfies_query)
        .map(|assessment| assessment.contributor)
        .collect();
    verified_contributors.sort();
    verified_contributors.dedup();
    if verified_contributors.is_empty() {
        Ok(Diagnosis::Unresolved)
    } else {
        Ok(Diagnosis::Missing {
            verified_contributors,
        })
    }
}

/// Test candidate assignments independently and roll back every trial.
pub fn assess_repairs(
    conn: &mut Connection,
    project: &str,
    task: &str,
    guardrails: &[RepairGuardrail],
) -> relate::Result<Vec<RepairAssessment>> {
    if matches(conn, project, task)? {
        return Ok(Vec::new());
    }
    let rows = conn
        .query_with_params(CANDIDATES, parameters(project, task))?
        .rows;
    let mut assessments = Vec::new();
    for row in rows {
        let Some(contributor) = row.first().and_then(|v| v.as_string()) else {
            continue;
        };
        let mut params = parameters(project, task);
        params.insert("contributor".into(), Value::String(contributor.into()));
        conn.begin()?;
        let trial = (|| -> relate::Result<RepairAssessment> {
            conn.query_with_params(PATCH, params)?;
            let satisfies_query = matches(conn, project, task)?;
            let mut guardrail_violations = Vec::new();
            for guardrail in guardrails {
                match guardrail {
                    RepairGuardrail::OneAssignedTaskPerContributor => {
                        let contributor_params = BTreeMap::from([(
                            "contributor".into(),
                            Value::String(contributor.into()),
                        )]);
                        let assigned_tasks = conn
                            .query_with_params(CONTRIBUTOR_TASKS, contributor_params)?
                            .rows;
                        if assigned_tasks.len() > 1 {
                            guardrail_violations
                                .push("This contributor already has another task".into());
                        }
                    }
                }
            }
            Ok(RepairAssessment {
                contributor: contributor.to_owned(),
                satisfies_query,
                guardrail_violations,
                edit_cost: 1,
            })
        })();
        // Roll back even if executing the trial failed.
        conn.rollback()?;
        assessments.push(trial?);
    }
    assessments.sort_by(|left, right| {
        right
            .satisfies_query
            .cmp(&left.satisfies_query)
            .then_with(|| {
                left.guardrail_violations
                    .len()
                    .cmp(&right.guardrail_violations.len())
            })
            .then_with(|| left.edit_cost.cmp(&right.edit_cost))
            .then_with(|| left.contributor.cmp(&right.contributor))
    });
    Ok(assessments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_missing_edge_without_persisting_it() -> relate::Result<()> {
        let db = demo_database()?;
        let mut conn = db.connect()?;
        assert_eq!(
            explain(&mut conn, "project-alpha", "task-1")?,
            Diagnosis::Missing {
                verified_contributors: vec!["contributor-a".into()],
            }
        );
        assert!(!matches(&mut conn, "project-alpha", "task-1")?);
        Ok(())
    }

    #[test]
    fn no_project_contributor_is_unresolved() -> relate::Result<()> {
        let db = demo_database_for(DemoScenario::NoProjectContributor)?;
        assert_eq!(
            explain(&mut db.connect()?, "project-alpha", "task-1")?,
            Diagnosis::Unresolved
        );
        Ok(())
    }

    #[test]
    fn reports_all_satisfying_contributors_without_persisting_repairs() -> relate::Result<()> {
        let db = demo_database_for(DemoScenario::MultipleCandidates)?;
        let mut conn = db.connect()?;
        assert_eq!(
            explain(&mut conn, "project-alpha", "task-1")?,
            Diagnosis::Missing {
                verified_contributors: vec!["contributor-a".into(), "contributor-b".into()],
            }
        );
        assert!(!matches(&mut conn, "project-alpha", "task-1")?);
        Ok(())
    }

    #[test]
    fn compares_candidates_against_guardrails_without_persisting_repairs() -> relate::Result<()> {
        let db = demo_database_for(DemoScenario::GuardrailCandidates)?;
        let mut conn = db.connect()?;
        let assessments = assess_repairs(
            &mut conn,
            "project-alpha",
            "task-1",
            &[RepairGuardrail::OneAssignedTaskPerContributor],
        )?;
        assert_eq!(assessments.len(), 2);
        assert_eq!(assessments[0].contributor, "contributor-b");
        assert!(assessments[0].satisfies_query);
        assert!(assessments[0].guardrail_violations.is_empty());
        assert_eq!(assessments[1].contributor, "contributor-a");
        assert!(assessments[1].satisfies_query);
        assert_eq!(
            assessments[1].guardrail_violations,
            vec!["This contributor already has another task"]
        );
        assert!(!matches(&mut conn, "project-alpha", "task-1")?);
        Ok(())
    }

    #[test]
    fn existing_answer_needs_no_repair() -> relate::Result<()> {
        let db = demo_database_for(DemoScenario::AssignmentPresent)?;
        let mut conn = db.connect()?;
        assert_eq!(
            explain(&mut conn, "project-alpha", "task-1")?,
            Diagnosis::Present
        );
        Ok(())
    }
}
