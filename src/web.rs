use axum::{
    extract::{Extension, Json, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{Html, Response},
    routing::{get, post},
    Router,
};
use graphbusters::{
    assess_repairs, change_review, demo_database_for, imported_graph, matches, DemoScenario,
    RepairGuardrail,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::error::Error;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use uuid::Uuid;

const SESSION_TTL: Duration = Duration::from_secs(60 * 60);
const MAX_ACTIVE_SESSIONS: usize = 32;

#[derive(Clone)]
struct AppState {
    imported_graphs: Arc<RwLock<HashMap<Uuid, StoredGraph>>>,
    secure_cookies: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            imported_graphs: Arc::default(),
            secure_cookies: false,
        }
    }
}

struct StoredGraph {
    graph: imported_graph::ImportedGraph,
    last_accessed: Instant,
}

impl AppState {
    fn graph_for_session(
        &self,
        session_id: Uuid,
    ) -> Result<Option<imported_graph::ImportedGraph>, (StatusCode, String)> {
        let mut graphs = self.imported_graphs.write().map_err(internal_error)?;
        remove_expired_graphs(&mut graphs);
        let Some(stored) = graphs.get_mut(&session_id) else {
            return Ok(None);
        };
        stored.last_accessed = Instant::now();
        Ok(Some(stored.graph.clone()))
    }

    fn store_graph(
        &self,
        session_id: Uuid,
        graph: imported_graph::ImportedGraph,
    ) -> Result<(), (StatusCode, String)> {
        let mut graphs = self.imported_graphs.write().map_err(internal_error)?;
        remove_expired_graphs(&mut graphs);
        if !graphs.contains_key(&session_id) && graphs.len() >= MAX_ACTIVE_SESSIONS {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "The app is at its temporary upload limit. Try again later.".into(),
            ));
        }
        graphs.insert(
            session_id,
            StoredGraph {
                graph,
                last_accessed: Instant::now(),
            },
        );
        Ok(())
    }
}

fn remove_expired_graphs(graphs: &mut HashMap<Uuid, StoredGraph>) {
    let now = Instant::now();
    graphs.retain(|_, stored| now.duration_since(stored.last_accessed) < SESSION_TTL);
}

#[derive(Deserialize)]
struct ImportRequest {
    format: String,
    graph: Option<imported_graph::ImportedGraph>,
    nodes_csv: Option<String>,
    edges_csv: Option<String>,
    query_json: Option<String>,
}

#[derive(Deserialize)]
struct DiagnoseRequest {
    scenario: String,
    project: String,
    task: String,
}

#[derive(Deserialize)]
struct ScenarioQuery {
    scenario: String,
}

pub async fn serve() -> Result<(), Box<dyn Error>> {
    let port = std::env::var("PORT")
        .unwrap_or_else(|_| "3000".into())
        .parse::<u16>()?;
    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let secure_cookies = match std::env::var("COOKIE_SECURE") {
        Ok(value) => value.parse::<bool>()?,
        Err(std::env::VarError::NotPresent) => false,
        Err(error) => return Err(Box::new(error)),
    };
    let state = AppState {
        secure_cookies,
        ..AppState::default()
    };
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    println!("GraphBusters UI listening on port {port}");
    axum::serve(listener, router(state)).await?;
    Ok(())
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/healthz", get(health))
        .route("/api/scenarios", get(scenarios))
        .route("/api/graph", get(graph))
        .route("/api/diagnose", post(diagnose))
        .route("/api/import", post(import_graph))
        .route("/api/imported-graph", get(get_imported_graph))
        .route("/api/diagnose-path", post(diagnose_path))
        .route("/api/review-change", post(review_graph_change))
        .route("/api/review-sample", get(review_sample))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            session_middleware,
        ))
        .with_state(state)
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../static/index.html"))
}

async fn health() -> StatusCode {
    StatusCode::OK
}

async fn session_middleware(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let session_id = get_session_id(request.headers()).unwrap_or_else(Uuid::new_v4);
    request.extensions_mut().insert(session_id);
    let mut response = next.run(request).await;

    let mut cookie = format!(
        "graphbusters_session={session_id}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}",
        SESSION_TTL.as_secs()
    );
    if state.secure_cookies {
        cookie.push_str("; Secure");
    }
    let value = HeaderValue::from_str(&cookie).expect("generated session cookie is a valid header");
    response.headers_mut().append(header::SET_COOKIE, value);
    response
}

fn get_session_id(headers: &HeaderMap) -> Option<Uuid> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find_map(|(name, value)| {
            (name == "graphbusters_session")
                .then(|| Uuid::parse_str(value).ok())
                .flatten()
        })
}

async fn scenarios() -> axum::Json<Value> {
    axum::Json(json!([
        {
            "id": "missing",
            "title": "Missing assignment",
            "description": "A project has a contributor and a task, but no assignment link."
        },
        {
            "id": "present",
            "title": "Assignment already present",
            "description": "The contributor is already assigned to the task, so no repair is needed."
        },
        {
            "id": "no-contributor",
            "title": "No project contributor",
            "description": "The task exists, but this project has no contributor to test."
        },
        {
            "id": "multiple-candidates",
            "title": "Multiple possible assignments",
            "description": "Either contributor could be assigned to the task."
        },
        {
            "id": "guardrail-candidates",
            "title": "Compare repairs against a rule",
            "description": "Both contributors could do the task, but one already has another assignment."
        }
    ]))
}

async fn graph(
    Query(query): Query<ScenarioQuery>,
) -> Result<axum::Json<Value>, (StatusCode, String)> {
    let scenario = parse_scenario(&query.scenario)?;
    let mut edges = vec![];
    let mut nodes = vec![
        json!({ "id": "project-alpha", "label": "Project", "kind": "Project" }),
        json!({ "id": "contributor-a", "label": "Contributor", "kind": "Contributor" }),
        json!({ "id": "task-1", "label": "Task", "kind": "Task" }),
    ];
    match scenario {
        DemoScenario::MissingAssignment => {
            edges.push(json!({
                "from": "project-alpha",
                "to": "contributor-a",
                "label": "HAS_CONTRIBUTOR"
            }));
        }
        DemoScenario::AssignmentPresent => {
            edges.push(json!({
                "from": "project-alpha",
                "to": "contributor-a",
                "label": "HAS_CONTRIBUTOR"
            }));
            edges.push(json!({
                "from": "contributor-a",
                "to": "task-1",
                "label": "ASSIGNED_TO"
            }));
        }
        DemoScenario::NoProjectContributor => {}
        DemoScenario::MultipleCandidates => {
            nodes.push(json!({
                "id": "contributor-b",
                "label": "Contributor",
                "kind": "Contributor"
            }));
            edges.push(json!({
                "from": "project-alpha",
                "to": "contributor-a",
                "label": "HAS_CONTRIBUTOR"
            }));
            edges.push(json!({
                "from": "project-alpha",
                "to": "contributor-b",
                "label": "HAS_CONTRIBUTOR"
            }));
        }
        DemoScenario::GuardrailCandidates => {
            nodes.push(json!({
                "id": "contributor-b",
                "label": "Contributor",
                "kind": "Contributor"
            }));
            nodes.push(json!({
                "id": "task-2",
                "label": "Task",
                "kind": "Task"
            }));
            edges.push(json!({
                "from": "project-alpha",
                "to": "contributor-a",
                "label": "HAS_CONTRIBUTOR"
            }));
            edges.push(json!({
                "from": "project-alpha",
                "to": "contributor-b",
                "label": "HAS_CONTRIBUTOR"
            }));
            edges.push(json!({
                "from": "contributor-a",
                "to": "task-2",
                "label": "ASSIGNED_TO"
            }));
        }
    }
    let layout = match scenario {
        DemoScenario::MultipleCandidates => "alternatives",
        DemoScenario::GuardrailCandidates => "guardrail",
        _ => "linear",
    };
    Ok(axum::Json(json!({
        "layout": layout,
        "nodes": nodes,
        "edges": edges
    })))
}

async fn diagnose(
    Json(request): Json<DiagnoseRequest>,
) -> Result<axum::Json<Value>, (StatusCode, String)> {
    let scenario = parse_scenario(&request.scenario)?;
    let db = demo_database_for(scenario).map_err(internal_error)?;
    let mut conn = db.connect().map_err(internal_error)?;
    let baseline_answer_present =
        matches(&mut conn, &request.project, &request.task).map_err(internal_error)?;
    let guardrails = if scenario == DemoScenario::GuardrailCandidates {
        vec![RepairGuardrail::OneAssignedTaskPerContributor]
    } else {
        Vec::new()
    };
    let assessments = assess_repairs(&mut conn, &request.project, &request.task, &guardrails)
        .map_err(internal_error)?;
    let answer_present_after_rollback =
        matches(&mut conn, &request.project, &request.task).map_err(internal_error)?;
    let verified_contributors: Vec<String> = assessments
        .iter()
        .filter(|assessment| assessment.satisfies_query)
        .map(|assessment| assessment.contributor.clone())
        .collect();
    let status = if baseline_answer_present {
        "present"
    } else if verified_contributors.is_empty() {
        "unresolved"
    } else {
        "missing"
    };
    let matching_demo_ids = request.project == "project-alpha" && request.task == "task-1";
    let supporting_facts = if !matching_demo_ids {
        Vec::new()
    } else if baseline_answer_present {
        vec![
            "project-alpha -[:HAS_CONTRIBUTOR]-> contributor-a".to_owned(),
            "contributor-a -[:ASSIGNED_TO]-> task-1".to_owned(),
        ]
    } else {
        assessments
            .iter()
            .map(|assessment| {
                format!(
                    "{} -[:HAS_CONTRIBUTOR]-> {}",
                    request.project, assessment.contributor
                )
            })
            .collect()
    };
    let hypothetical_repairs: Vec<Value> = assessments
        .iter()
        .enumerate()
        .map(|(index, assessment)| {
            let rank_reason = if !assessment.satisfies_query {
                "This trial did not return a result, so query-matching candidates rank first."
                    .to_owned()
            } else if guardrails.is_empty() {
                "Matches the query; ties use edit cost, then contributor ID.".to_owned()
            } else if assessment.guardrail_violations.is_empty() {
                "Matches the query and passes all checked rules; fewer conflicts rank first, then edit cost and contributor ID."
                    .to_owned()
            } else {
                format!(
                    "Matches the query but has {} rule conflict(s); fewer conflicts rank first, then edit cost and contributor ID.",
                    assessment.guardrail_violations.len()
                )
            };
            json!({
                "contributor": assessment.contributor,
                "edge": format!("{} -[:ASSIGNED_TO]-> {}", assessment.contributor, request.task),
                "supporting_edge": format!("{} -[:HAS_CONTRIBUTOR]-> {}", request.project, assessment.contributor),
                "rank_reason": rank_reason,
                "satisfies_query": assessment.satisfies_query,
                "guardrail_violations": assessment.guardrail_violations,
                "passes_guardrails": assessment.guardrail_violations.is_empty(),
                "edit_cost": assessment.edit_cost,
                "rank": index + 1
            })
        })
        .collect();
    let guardrail_names: Vec<&str> = guardrails
        .iter()
        .map(|guardrail| match guardrail {
            RepairGuardrail::OneAssignedTaskPerContributor => {
                "At most one assigned task per contributor"
            }
        })
        .collect();
    let explanation = match status {
        "present" => "The path already exists. No change was needed.".to_owned(),
        "missing" if guardrails.is_empty() => {
            "Each candidate is connected to the project. The app tested an assignment for each one, \
             then rolled it back."
                .to_owned()
        }
        "missing" => "Each candidate was tested separately and rolled back. Candidates that match the query and break fewer rules rank first. Ties are ordered by edit cost, then contributor ID.".to_owned(),
        _ => "There is no contributor on this project to test for this task.".to_owned(),
    };

    let response = json!({
        "status": status,
        "verified_contributors": verified_contributors,
        "baseline_answer_present": baseline_answer_present,
        "supporting_facts": supporting_facts,
        "hypothetical_repairs": hypothetical_repairs,
        "guardrails": guardrail_names,
        "answer_present_after_rollback": answer_present_after_rollback,
        "explanation": explanation
    });

    Ok(axum::Json(response))
}

async fn import_graph(
    State(state): State<AppState>,
    Extension(session_id): Extension<Uuid>,
    Json(request): Json<ImportRequest>,
) -> Result<Json<imported_graph::ImportedGraph>, (StatusCode, String)> {
    let graph = match request.format.as_str() {
        "json" => request
            .graph
            .ok_or_else(|| bad_request("Choose a JSON file that contains nodes and edges."))?,
        "csv" => {
            let nodes_csv = request
                .nodes_csv
                .ok_or_else(|| bad_request("Choose a nodes CSV file."))?;
            let edges_csv = request
                .edges_csv
                .ok_or_else(|| bad_request("Choose an edges CSV file."))?;
            let query = request
                .query_json
                .map(|input| {
                    serde_json::from_str::<imported_graph::PathQuery>(&input).map_err(bad_request)
                })
                .transpose()?;
            imported_graph::ImportedGraph {
                nodes: parse_nodes_csv(&nodes_csv).map_err(bad_request)?,
                edges: parse_edges_csv(&edges_csv).map_err(bad_request)?,
                query,
            }
        }
        _ => return Err(bad_request("Choose JSON or CSV as the import format.")),
    };
    graph.validate().map_err(bad_request)?;

    state.store_graph(session_id, graph.clone())?;
    Ok(Json(graph))
}

async fn get_imported_graph(
    State(state): State<AppState>,
    Extension(session_id): Extension<Uuid>,
) -> Result<Json<Option<imported_graph::ImportedGraph>>, (StatusCode, String)> {
    let graph = state.graph_for_session(session_id)?;
    Ok(Json(graph))
}

async fn diagnose_path(
    State(state): State<AppState>,
    Extension(session_id): Extension<Uuid>,
    Json(query): Json<imported_graph::PathQuery>,
) -> Result<Json<imported_graph::PathDiagnosis>, (StatusCode, String)> {
    let graph = state
        .graph_for_session(session_id)?
        .ok_or_else(|| bad_request("Import a graph before checking a path."))?;
    let diagnosis = imported_graph::diagnose(&graph, &query).map_err(bad_request)?;
    Ok(Json(diagnosis))
}

async fn review_graph_change(
    Json(request): Json<change_review::ReviewRequest>,
) -> Result<Json<change_review::GraphChangeReport>, (StatusCode, String)> {
    let report = change_review::review(&request).map_err(bad_request)?;
    Ok(Json(report))
}

async fn review_sample() -> Result<Json<change_review::ReviewRequest>, (StatusCode, String)> {
    let before = serde_json::from_str(include_str!("../sample-data/graph-before.json"))
        .map_err(internal_error)?;
    let after = serde_json::from_str(include_str!("../sample-data/graph-after.json"))
        .map_err(internal_error)?;
    let contracts = serde_json::from_str(include_str!("../sample-data/graph-contracts.json"))
        .map_err(internal_error)?;
    Ok(Json(change_review::ReviewRequest {
        before,
        after,
        contracts,
    }))
}

fn parse_nodes_csv(input: &str) -> Result<Vec<imported_graph::GraphNode>, String> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(input.as_bytes());
    let headers = reader.headers().map_err(|error| error.to_string())?.clone();
    require_csv_columns(&headers, &["id", "label"])?;
    let mut nodes = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|error| error.to_string())?;
        let properties = csv_field(&record, &headers, "properties_json", false)?
            .filter(|value| !value.is_empty())
            .map(|value| {
                serde_json::from_str::<Map<String, Value>>(&value).map_err(|error| {
                    format!("The properties_json value must be a JSON object: {error}")
                })
            })
            .transpose()?
            .unwrap_or_default();
        nodes.push(imported_graph::GraphNode {
            id: csv_field(&record, &headers, "id", true)?.unwrap_or_default(),
            label: csv_field(&record, &headers, "label", true)?.unwrap_or_default(),
            properties,
        });
    }
    Ok(nodes)
}

fn parse_edges_csv(input: &str) -> Result<Vec<imported_graph::GraphEdge>, String> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(input.as_bytes());
    let headers = reader.headers().map_err(|error| error.to_string())?.clone();
    require_csv_columns(&headers, &["from", "type", "to"])?;
    let mut edges = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|error| error.to_string())?;
        edges.push(imported_graph::GraphEdge {
            from: csv_field(&record, &headers, "from", true)?.unwrap_or_default(),
            kind: csv_field(&record, &headers, "type", true)?.unwrap_or_default(),
            to: csv_field(&record, &headers, "to", true)?.unwrap_or_default(),
            source: csv_field(&record, &headers, "source", false)?
                .filter(|value| !value.is_empty()),
            observed_at: csv_field(&record, &headers, "observed_at", false)?
                .filter(|value| !value.is_empty()),
            note: csv_field(&record, &headers, "note", false)?.filter(|value| !value.is_empty()),
        });
    }
    Ok(edges)
}

fn require_csv_columns(headers: &csv::StringRecord, required: &[&str]) -> Result<(), String> {
    for column in required {
        if !headers.iter().any(|header| header == *column) {
            return Err(format!("Add the '{column}' column to the CSV header."));
        }
    }
    Ok(())
}

fn csv_field(
    record: &csv::StringRecord,
    headers: &csv::StringRecord,
    name: &str,
    required: bool,
) -> Result<Option<String>, String> {
    let Some(index) = headers.iter().position(|header| header == name) else {
        return if required {
            Err(format!("Add the '{name}' column to the CSV header."))
        } else {
            Ok(None)
        };
    };
    let value = record
        .get(index)
        .ok_or_else(|| format!("A CSV row has no value in the '{name}' column."))?;
    Ok(Some(value.to_owned()))
}

fn parse_scenario(scenario: &str) -> Result<DemoScenario, (StatusCode, String)> {
    match scenario {
        "missing" => Ok(DemoScenario::MissingAssignment),
        "present" => Ok(DemoScenario::AssignmentPresent),
        "no-contributor" => Ok(DemoScenario::NoProjectContributor),
        "multiple-candidates" => Ok(DemoScenario::MultipleCandidates),
        "guardrail-candidates" => Ok(DemoScenario::GuardrailCandidates),
        _ => Err((
            StatusCode::BAD_REQUEST,
            "Choose one of the listed scenarios.".into(),
        )),
    }
}

fn internal_error(error: impl std::fmt::Display) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

fn bad_request(error: impl std::fmt::Display) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_graphs_are_isolated_by_session() {
        let state = AppState::default();
        let first_session = Uuid::new_v4();
        let second_session = Uuid::new_v4();
        let graph = imported_graph::ImportedGraph {
            nodes: Vec::new(),
            edges: Vec::new(),
            query: None,
        };

        state.store_graph(first_session, graph).unwrap();

        assert!(state.graph_for_session(first_session).unwrap().is_some());
        assert!(state.graph_for_session(second_session).unwrap().is_none());
    }

    #[test]
    fn session_cookie_parser_ignores_invalid_values() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("graphbusters_session=not-a-uuid"),
        );
        assert_eq!(get_session_id(&headers), None);
    }

    #[tokio::test]
    async fn diagnosis_repairs_explain_their_evidence_and_query_effect() {
        let response = diagnose(Json(DiagnoseRequest {
            scenario: "missing".into(),
            project: "project-alpha".into(),
            task: "task-1".into(),
        }))
        .await
        .unwrap();
        let axum::Json(response) = response;
        let repair = &response["hypothetical_repairs"][0];

        assert_eq!(
            repair["supporting_edge"],
            "project-alpha -[:HAS_CONTRIBUTOR]-> contributor-a"
        );
        assert!(repair["rank_reason"]
            .as_str()
            .unwrap()
            .contains("ties use edit cost"));
        assert_eq!(repair["satisfies_query"], true);
    }

    #[tokio::test]
    async fn diagnosis_explains_rule_based_repair_ranking() {
        let response = diagnose(Json(DiagnoseRequest {
            scenario: "guardrail-candidates".into(),
            project: "project-alpha".into(),
            task: "task-1".into(),
        }))
        .await
        .unwrap();
        let axum::Json(response) = response;
        let repairs = response["hypothetical_repairs"].as_array().unwrap();

        assert!(repairs[0]["rank_reason"]
            .as_str()
            .unwrap()
            .contains("passes all checked rules"));
        assert!(repairs[1]["rank_reason"]
            .as_str()
            .unwrap()
            .contains("rule conflict"));
    }

    #[tokio::test]
    async fn bundled_graph_review_sample_returns_regressions_and_recoveries() {
        let Json(request) = review_sample().await.unwrap();
        let Json(report) = review_graph_change(Json(request)).await.unwrap();

        assert_eq!(report.summary.regressed_contracts, 1);
        assert_eq!(report.summary.recovered_contracts, 1);
        assert_eq!(report.summary.passing_contracts, 1);
    }

    #[tokio::test]
    async fn graph_review_rejects_empty_contract_lists() {
        let Json(mut request) = review_sample().await.unwrap();
        request.contracts.clear();

        assert!(matches!(
            review_graph_change(Json(request)).await,
            Err((StatusCode::BAD_REQUEST, message)) if message.contains("at least one path contract")
        ));
    }

    #[test]
    fn csv_import_retains_edge_provenance_and_node_properties() {
        let nodes = parse_nodes_csv(
            "id,label,properties_json\np,Project,\"{\"\"name\"\":\"\"Orchid\"\"}\"\nt,Task,{}\n",
        )
        .unwrap();
        let edges = parse_edges_csv(
            "from,type,to,source,observed_at,note\np,OWNS,t,planning-export,2026-01-15,Reviewed\n",
        )
        .unwrap();

        assert_eq!(nodes[0].properties["name"], "Orchid");
        assert_eq!(edges[0].source.as_deref(), Some("planning-export"));
        assert_eq!(edges[0].observed_at.as_deref(), Some("2026-01-15"));
        assert_eq!(edges[0].note.as_deref(), Some("Reviewed"));
    }

    #[test]
    fn csv_import_accepts_optional_provenance_columns() {
        let edges = parse_edges_csv("from,type,to\np,OWNS,t\n").unwrap();
        assert_eq!(edges[0].source, None);
        assert_eq!(edges[0].observed_at, None);
        assert_eq!(edges[0].note, None);
    }

    #[test]
    fn csv_import_rejects_missing_required_columns() {
        let error = parse_edges_csv("from,to\np,t\n").unwrap_err();
        assert!(error.contains("type"));
    }
}
