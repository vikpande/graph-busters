use crate::imported_graph::{self, GraphEdge, GraphNode, ImportedGraph, PathQuery};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const MAX_CONTRACTS: usize = 100;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewRequest {
    pub before: ImportedGraph,
    pub after: ImportedGraph,
    pub contracts: Vec<PathContract>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PathContract {
    pub id: String,
    pub name: String,
    pub query: PathQuery,
}

#[derive(Clone, Debug, Serialize)]
pub struct GraphChangeReport {
    pub nodes: NodeChanges,
    pub edges: EdgeChanges,
    pub contracts: Vec<ContractReview>,
    pub summary: ReviewSummary,
}

#[derive(Clone, Debug, Serialize)]
pub struct NodeChanges {
    pub added: Vec<GraphNode>,
    pub removed: Vec<GraphNode>,
    pub updated: Vec<NodeUpdate>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NodeUpdate {
    pub before: GraphNode,
    pub after: GraphNode,
}

#[derive(Clone, Debug, Serialize)]
pub struct EdgeChanges {
    pub added: Vec<GraphEdge>,
    pub removed: Vec<GraphEdge>,
    pub updated: Vec<EdgeUpdate>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EdgeUpdate {
    pub before: GraphEdge,
    pub after: GraphEdge,
}

#[derive(Clone, Debug, Serialize)]
pub struct ContractReview {
    pub id: String,
    pub name: String,
    pub before_passes: bool,
    pub after_passes: bool,
    pub status: ContractStatus,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContractStatus {
    Passing,
    Regressed,
    Recovered,
    Failing,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReviewSummary {
    pub added_nodes: usize,
    pub removed_nodes: usize,
    pub updated_nodes: usize,
    pub added_edges: usize,
    pub removed_edges: usize,
    pub updated_edges: usize,
    pub passing_contracts: usize,
    pub regressed_contracts: usize,
    pub recovered_contracts: usize,
    pub failing_contracts: usize,
}

pub fn review(request: &ReviewRequest) -> Result<GraphChangeReport, String> {
    if request.contracts.is_empty() {
        return Err("Add at least one path contract to review.".into());
    }
    if request.contracts.len() > MAX_CONTRACTS {
        return Err(format!(
            "A review can include up to {MAX_CONTRACTS} path contracts."
        ));
    }

    validate_snapshot(&request.before)?;
    validate_snapshot(&request.after)?;

    let mut contract_ids = HashSet::new();
    for contract in &request.contracts {
        if contract.id.trim().is_empty() || contract.name.trim().is_empty() {
            return Err("Each path contract needs an ID and a name.".into());
        }
        if !contract_ids.insert(contract.id.as_str()) {
            return Err(format!(
                "Path contract IDs must be unique. Duplicate: {}",
                contract.id
            ));
        }
    }

    let nodes = compare_nodes(&request.before, &request.after);
    let edges = compare_edges(&request.before, &request.after);
    let contracts = request
        .contracts
        .iter()
        .map(|contract| {
            let before_passes = imported_graph::path_exists(&request.before, &contract.query)?;
            let after_passes = imported_graph::path_exists(&request.after, &contract.query)?;
            let status = match (before_passes, after_passes) {
                (true, true) => ContractStatus::Passing,
                (true, false) => ContractStatus::Regressed,
                (false, true) => ContractStatus::Recovered,
                (false, false) => ContractStatus::Failing,
            };
            Ok(ContractReview {
                id: contract.id.clone(),
                name: contract.name.clone(),
                before_passes,
                after_passes,
                status,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let summary = ReviewSummary {
        added_nodes: nodes.added.len(),
        removed_nodes: nodes.removed.len(),
        updated_nodes: nodes.updated.len(),
        added_edges: edges.added.len(),
        removed_edges: edges.removed.len(),
        updated_edges: edges.updated.len(),
        passing_contracts: contracts
            .iter()
            .filter(|contract| contract.status == ContractStatus::Passing)
            .count(),
        regressed_contracts: contracts
            .iter()
            .filter(|contract| contract.status == ContractStatus::Regressed)
            .count(),
        recovered_contracts: contracts
            .iter()
            .filter(|contract| contract.status == ContractStatus::Recovered)
            .count(),
        failing_contracts: contracts
            .iter()
            .filter(|contract| contract.status == ContractStatus::Failing)
            .count(),
    };

    Ok(GraphChangeReport {
        nodes,
        edges,
        contracts,
        summary,
    })
}

pub fn tested_restorations<'a>(
    graph: &ImportedGraph,
    contract: &PathContract,
    removed: &'a [GraphEdge],
) -> Result<Vec<&'a GraphEdge>, String> {
    if imported_graph::path_exists(graph, &contract.query)? {
        return Ok(Vec::new());
    }
    Ok(removed
        .iter()
        .filter(|edge| imported_graph::path_with_edge(graph, &contract.query, edge))
        .collect())
}

fn validate_snapshot(graph: &ImportedGraph) -> Result<(), String> {
    let mut snapshot = graph.clone();
    snapshot.query = None;
    if snapshot.nodes.is_empty() && snapshot.edges.is_empty() {
        return Ok(());
    }
    snapshot.validate()
}

fn compare_nodes(before: &ImportedGraph, after: &ImportedGraph) -> NodeChanges {
    let before_by_id: HashMap<&str, &GraphNode> = before
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let after_by_id: HashMap<&str, &GraphNode> = after
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut changes = NodeChanges {
        added: Vec::new(),
        removed: Vec::new(),
        updated: Vec::new(),
    };

    for node in &before.nodes {
        match after_by_id.get(node.id.as_str()) {
            Some(updated) if *updated != node => changes.updated.push(NodeUpdate {
                before: node.clone(),
                after: (*updated).clone(),
            }),
            Some(_) => {}
            None => changes.removed.push(node.clone()),
        }
    }
    for node in &after.nodes {
        if !before_by_id.contains_key(node.id.as_str()) {
            changes.added.push(node.clone());
        }
    }
    changes.added.sort_by(|left, right| left.id.cmp(&right.id));
    changes
        .removed
        .sort_by(|left, right| left.id.cmp(&right.id));
    changes
        .updated
        .sort_by(|left, right| left.before.id.cmp(&right.before.id));
    changes
}

fn compare_edges(before: &ImportedGraph, after: &ImportedGraph) -> EdgeChanges {
    let mut before_edges = before.edges.clone();
    let mut remaining_after = after.edges.clone();
    before_edges.sort_by(compare_edge_records);
    remaining_after.sort_by(compare_edge_records);

    let mut unmatched_before = Vec::new();
    for edge in before_edges {
        if let Some(index) = remaining_after
            .iter()
            .position(|candidate| candidate == &edge)
        {
            remaining_after.remove(index);
        } else {
            unmatched_before.push(edge);
        }
    }

    let mut changes = EdgeChanges {
        added: Vec::new(),
        removed: Vec::new(),
        updated: Vec::new(),
    };
    for edge in unmatched_before {
        if let Some(index) = remaining_after
            .iter()
            .position(|candidate| same_relationship(candidate, &edge))
        {
            changes.updated.push(EdgeUpdate {
                before: edge,
                after: remaining_after.remove(index),
            });
        } else {
            changes.removed.push(edge);
        }
    }
    changes.added = remaining_after;
    changes.added.sort_by(compare_edge_records);
    changes.removed.sort_by(compare_edge_records);
    changes
        .updated
        .sort_by(|left, right| compare_edge_records(&left.before, &right.before));
    changes
}

fn same_relationship(left: &GraphEdge, right: &GraphEdge) -> bool {
    left.from == right.from && left.kind == right.kind && left.to == right.to
}

fn compare_edge_records(left: &GraphEdge, right: &GraphEdge) -> std::cmp::Ordering {
    (
        &left.from,
        &left.kind,
        &left.to,
        &left.source,
        &left.observed_at,
        &left.note,
    )
        .cmp(&(
            &right.from,
            &right.kind,
            &right.to,
            &right.source,
            &right.observed_at,
            &right.note,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    fn node(id: &str, label: &str) -> GraphNode {
        GraphNode {
            id: id.into(),
            label: label.into(),
            properties: Map::new(),
        }
    }

    fn edge(from: &str, kind: &str, to: &str) -> GraphEdge {
        GraphEdge {
            from: from.into(),
            kind: kind.into(),
            to: to.into(),
            source: None,
            observed_at: None,
            note: None,
        }
    }

    fn contract(id: &str, end_id: &str, labels: &[&str], edge_types: &[&str]) -> PathContract {
        PathContract {
            id: id.into(),
            name: id.into(),
            query: PathQuery {
                start_id: "service".into(),
                end_id: end_id.into(),
                node_labels: labels.iter().map(|label| (*label).into()).collect(),
                edge_types: edge_types
                    .iter()
                    .map(|edge_type| (*edge_type).into())
                    .collect(),
            },
        }
    }

    fn review_fixture() -> ReviewRequest {
        let nodes = vec![
            node("service", "Service"),
            node("morgan", "Engineer"),
            node("river", "Engineer"),
            node("incident", "Incident"),
        ];
        let before = ImportedGraph {
            nodes: nodes.clone(),
            edges: vec![
                edge("service", "HAS_ON_CALL", "morgan"),
                edge("service", "HAS_ON_CALL", "river"),
                edge("morgan", "RESPONDED_TO", "incident"),
            ],
            query: None,
        };
        let after = ImportedGraph {
            nodes: [nodes, vec![node("sky", "Engineer")]].concat(),
            edges: vec![
                edge("service", "HAS_ON_CALL", "river"),
                edge("river", "RESPONDED_TO", "incident"),
                edge("service", "HAS_ON_CALL", "sky"),
            ],
            query: None,
        };
        ReviewRequest {
            before,
            after,
            contracts: vec![
                contract(
                    "morgan-on-call",
                    "morgan",
                    &["Service", "Engineer"],
                    &["HAS_ON_CALL"],
                ),
                contract(
                    "sky-on-call",
                    "sky",
                    &["Service", "Engineer"],
                    &["HAS_ON_CALL"],
                ),
                contract(
                    "incident-response",
                    "incident",
                    &["Service", "Engineer", "Incident"],
                    &["HAS_ON_CALL", "RESPONDED_TO"],
                ),
            ],
        }
    }

    #[test]
    fn reports_regressions_recoveries_and_snapshot_changes() {
        let report = review(&review_fixture()).unwrap();

        assert_eq!(report.contracts[0].status, ContractStatus::Regressed);
        assert_eq!(report.contracts[1].status, ContractStatus::Recovered);
        assert_eq!(report.contracts[2].status, ContractStatus::Passing);
        assert_eq!(report.summary.regressed_contracts, 1);
        assert_eq!(report.summary.recovered_contracts, 1);
        assert_eq!(report.summary.passing_contracts, 1);
        assert_eq!(report.summary.added_nodes, 1);
        assert_eq!(report.summary.added_edges, 2);
        assert_eq!(report.summary.removed_edges, 2);
    }

    #[test]
    fn reports_provenance_edits_as_updated_edges() {
        let mut request = review_fixture();
        request.after.edges[0].source = Some("new-roster.csv".into());
        request.before.edges[1].source = Some("old-roster.csv".into());

        let report = review(&request).unwrap();
        assert!(report
            .edges
            .updated
            .iter()
            .any(
                |change| change.before.source.as_deref() == Some("old-roster.csv")
                    && change.after.source.as_deref() == Some("new-roster.csv")
            ));
    }

    #[test]
    fn reports_node_property_updates() {
        let mut request = review_fixture();
        request.after.nodes[0]
            .properties
            .insert("owner".into(), "Operations".into());

        let report = review(&request).unwrap();
        assert_eq!(report.summary.updated_nodes, 1);
        assert_eq!(
            report.nodes.updated[0].after.properties["owner"],
            "Operations"
        );
    }

    #[test]
    fn treats_an_empty_after_snapshot_as_a_contract_regression() {
        let mut request = review_fixture();
        request.after.nodes.clear();
        request.after.edges.clear();

        let report = review(&request).unwrap();
        assert_eq!(report.summary.regressed_contracts, 2);
        assert_eq!(report.summary.failing_contracts, 1);
        assert_eq!(report.summary.removed_nodes, 4);
        assert_eq!(report.summary.removed_edges, 3);
    }

    #[test]
    fn rejects_duplicate_contract_ids() {
        let mut request = review_fixture();
        request.contracts[1].id = request.contracts[0].id.clone();
        assert!(review(&request).unwrap_err().contains("IDs must be unique"));
    }
}
