//! Projects an item might be filed in, and items a project might take in,
//! read off the citation graph (projects.md sec. 6): for an item and a
//! project it is not in, how many members it cites, how many cite it, and
//! how many works it and the members both cite. One threshold and one
//! strength serve both directions.
//!
//! A work is named by keys: `p:<index>` for a citation that resolves to a
//! library record, else the identifier keys and the reference-text key the
//! missing-works grouping uses (`missing::id_key`, `missing::text_key`,
//! exact match only). One of the item's citations is shared with a project
//! when any of its keys is among the keys of the members' citations, and is
//! counted once under the first such key, so a DOI read from the text and
//! the same DOI in a reference entry are one work.

use super::lookup::NetworkEdges;
use super::missing::{id_key, text_key, MIN_KEY_CHARS};
use super::papers::CitationTables;
use super::references::DocRefs;
use super::related::fold;
use super::store::PaperStore;
use super::types::{ItemSuggestionDto, ProjectSuggestionDto};
use super::LibraryEntry;
use crate::errors::AppResult;
use std::collections::{HashMap, HashSet};

/// The most suggestions one answer carries.
pub const MAX_SUGGESTIONS: usize = 3;
/// Shared references count up to this many toward the score.
pub const SHARED_CAP: u32 = 10;
/// With no citation either way, this many shared references suggest.
pub const MIN_SHARED: u32 = 3;
/// The most items one project's suggestions carry.
pub const MAX_ITEM_SUGGESTIONS: usize = 8;
/// A suggestion tied by shared references alone links to at most this many
/// members, the ones it shares the most with.
pub const MAX_LINKED: usize = 3;

/// Whether an item and a set of members are tied at all: a citation either
/// way, or [`MIN_SHARED`] shared references.
fn ties(cites: u32, cited_by: u32, shared: u32) -> bool {
    cites + cited_by > 0 || shared >= MIN_SHARED
}

/// How strongly: a citation either way counts double, shared references
/// up to [`SHARED_CAP`] once each.
fn strength(cites: u32, cited_by: u32, shared: u32) -> u32 {
    2 * (cites + cited_by) + shared.min(SHARED_CAP)
}

/// Each paper's citations as works, a work being its keys in preference
/// order. Indexed like `PaperStore::papers`.
pub(super) fn works_by_paper(
    store: &PaperStore,
    tables: &CitationTables<'_>,
    entries: &[LibraryEntry],
    refs: &DocRefs,
    network: &NetworkEdges,
) -> Vec<Vec<Vec<String>>> {
    let mut works: Vec<Vec<Vec<String>>> = vec![Vec::new(); store.papers.len()];
    let resolved = |index: usize| vec![format!("p:{index}")];
    for entry in entries {
        let Some(cites) = entry.cites.as_ref() else {
            continue;
        };
        let path = entry.path.to_string_lossy();
        let Some(&holder) = tables.by_path.get(path.as_ref()) else {
            continue;
        };
        for reference in refs.get(&entry.path).map(|l| l.as_slice()).unwrap_or(&[]) {
            match tables.resolve_reference(reference, holder) {
                Some(target) if target == holder => {}
                Some(target) => works[holder].push(resolved(target)),
                None => {
                    let mut keys: Vec<String> = reference.ids.iter().map(id_key).collect();
                    let text = text_key(reference);
                    if text.len() >= MIN_KEY_CHARS {
                        keys.push(format!("t:{text}"));
                    }
                    if !keys.is_empty() {
                        works[holder].push(keys);
                    }
                }
            }
        }
        for id in cites {
            match tables.by_id.get(id) {
                Some(&target) if target == holder => {}
                Some(&target) => works[holder].push(resolved(target)),
                None => works[holder].push(vec![id_key(id)]),
            }
        }
    }
    for (index, paper) in store.papers.iter().enumerate() {
        for id in paper.citation_ids() {
            for cited in network.refs.get(&id).map(Vec::as_slice).unwrap_or(&[]) {
                match tables.by_id.get(cited) {
                    Some(&target) if target == index => {}
                    Some(&target) => works[index].push(resolved(target)),
                    None => works[index].push(vec![id_key(cited)]),
                }
            }
        }
    }
    works
}

/// `works_by_paper` plus what the network says cites each item, as the
/// citer's own work, so every citation the library knows of is a work of
/// the citing item.
pub(super) fn cited_works(
    store: &PaperStore,
    tables: &CitationTables<'_>,
    entries: &[LibraryEntry],
    refs: &DocRefs,
    network: &NetworkEdges,
) -> Vec<Vec<Vec<String>>> {
    let mut works = works_by_paper(store, tables, entries, refs, network);
    for (index, paper) in store.papers.iter().enumerate() {
        for id in paper.citation_ids() {
            for citing in network.cites.get(&id).map(Vec::as_slice).unwrap_or(&[]) {
                if let Some(&source) = tables.by_id.get(citing) {
                    if source != index {
                        works[source].push(vec![format!("p:{index}")]);
                    }
                }
            }
        }
    }
    works
}

/// "cites 2 members, cited by 1 member, shares 4 references".
fn item_reason(cites: u32, cited_by: u32, shared: u32) -> String {
    let members = |n: u32| if n == 1 { "member" } else { "members" };
    let mut parts: Vec<String> = Vec::new();
    if cites > 0 {
        parts.push(format!("cites {cites} {}", members(cites)));
    }
    if cited_by > 0 {
        parts.push(format!("cited by {cited_by} {}", members(cited_by)));
    }
    if shared > 0 {
        let noun = if shared == 1 {
            "reference"
        } else {
            "references"
        };
        parts.push(format!("shares {shared} {noun}"));
    }
    parts.join(", ")
}

/// "cites 2 papers in it, cited by 1 paper in it, shares 4 references with it".
fn reason(cites: u32, cited_by: u32, shared: u32) -> String {
    let papers = |n: u32| if n == 1 { "paper" } else { "papers" };
    let mut parts: Vec<String> = Vec::new();
    if cites > 0 {
        parts.push(format!("cites {cites} {} in it", papers(cites)));
    }
    if cited_by > 0 {
        parts.push(format!("cited by {cited_by} {} in it", papers(cited_by)));
    }
    if shared > 0 {
        let noun = if shared == 1 {
            "reference"
        } else {
            "references"
        };
        parts.push(format!("shares {shared} {noun} with it"));
    }
    parts.join(", ")
}

impl PaperStore {
    /// The projects `paper_id` is not in that the citation graph ties it
    /// to, strongest first, at most [`MAX_SUGGESTIONS`]. Score:
    /// `2 * (cites + cited_by) + min(shared_refs, SHARED_CAP)`, divided by
    /// the square root of the project's size so a big project does not win
    /// on size alone. A project is suggested when the item cites or is
    /// cited by a member, or shares at least [`MIN_SHARED`] references
    /// with the members. An id that names no item answers empty. The
    /// tables are built once per call.
    pub fn suggest_projects(
        &self,
        paper_id: &str,
        entries: &[LibraryEntry],
        refs: &DocRefs,
        network: &NetworkEdges,
    ) -> Vec<ProjectSuggestionDto> {
        let Ok(own) = self.live_index(paper_id) else {
            return Vec::new();
        };
        let own_id = self.papers[own].id.as_str();
        let tables = self.citation_tables();
        let (cites, cited_by, _) = self.link_indices(own, &tables, entries, refs, network);
        let works = works_by_paper(self, &tables, entries, refs, network);
        let index_of: std::collections::HashMap<&str, usize> = self
            .papers
            .iter()
            .enumerate()
            .map(|(index, paper)| (paper.id.as_str(), index))
            .collect();

        let mut projects: Vec<_> = self.projects.iter().collect();
        projects.sort_by_key(|project| project.order);
        let mut out: Vec<ProjectSuggestionDto> = Vec::new();
        for project in projects {
            if project.paper_ids.iter().any(|id| id == own_id) {
                continue;
            }
            let members: HashSet<usize> = project
                .paper_ids
                .iter()
                .filter_map(|id| index_of.get(id.as_str()).copied())
                .filter(|&index| index != own)
                .collect();
            if members.is_empty() {
                continue;
            }
            let count = |list: &[usize]| list.iter().filter(|i| members.contains(i)).count() as u32;
            let n_cites = count(&cites);
            let n_cited_by = count(&cited_by);
            let member_keys: HashSet<&str> = members
                .iter()
                .flat_map(|&m| works[m].iter().flatten().map(String::as_str))
                .collect();
            let mut shared: HashSet<&str> = HashSet::new();
            for work in &works[own] {
                if let Some(key) = work.iter().find(|key| member_keys.contains(key.as_str())) {
                    shared.insert(key.as_str());
                }
            }
            let n_shared = shared.len() as u32;
            if !ties(n_cites, n_cited_by, n_shared) {
                continue;
            }
            let raw = strength(n_cites, n_cited_by, n_shared);
            let score = raw as f32 / (members.len() as f32).sqrt();
            out.push(ProjectSuggestionDto {
                project_id: project.id.clone(),
                name: project.name.clone(),
                score,
                cites: n_cites,
                cited_by: n_cited_by,
                shared_refs: n_shared,
                reason: reason(n_cites, n_cited_by, n_shared),
            });
        }
        // Stable: equal scores keep the projects' stored order.
        out.sort_by(|a, b| b.score.total_cmp(&a.score));
        out.truncate(MAX_SUGGESTIONS);
        out
    }

    /// The items outside `project_id` that the citation graph ties to its
    /// members, strongest first, at most [`MAX_ITEM_SUGGESTIONS`]: the
    /// reverse of `suggest_projects`, with its threshold and its strength
    /// (unnormalized, the project being the same for every candidate).
    /// Only items (`is_paper`) are suggested, never one that is a member's
    /// work under another record (a shared identifier or an identical
    /// file). A citation of a member counts as a citation, not also as a
    /// shared reference. Ties break by item id. Empty for a project with no
    /// members; an error for an id that names no project.
    pub fn suggest_items(
        &self,
        project_id: &str,
        entries: &[LibraryEntry],
        refs: &DocRefs,
        network: &NetworkEdges,
    ) -> AppResult<Vec<ItemSuggestionDto>> {
        let project = &self.projects[self.project_index(project_id)?];
        let index_of: HashMap<&str, usize> = self
            .papers
            .iter()
            .enumerate()
            .map(|(index, paper)| (paper.id.as_str(), index))
            .collect();
        let members: HashSet<usize> = project
            .paper_ids
            .iter()
            .filter_map(|id| index_of.get(id.as_str()).copied())
            .collect();
        if members.is_empty() {
            return Ok(Vec::new());
        }
        let tables = self.citation_tables();
        let works = cited_works(self, &tables, entries, refs, network);
        let folded: Vec<Vec<Vec<&str>>> = works.iter().map(|w| fold(w)).collect();
        let resolved = |key: &str| key.strip_prefix("p:")?.parse::<usize>().ok();
        // Per item, the items it cites.
        let cites_of: Vec<HashSet<usize>> = folded
            .iter()
            .enumerate()
            .map(|(index, item)| {
                item.iter()
                    .flatten()
                    .filter_map(|key| resolved(key))
                    .filter(|&cited| cited != index)
                    .collect()
            })
            .collect();
        // Key -> the members citing a work under it.
        let mut holders: HashMap<&str, HashSet<usize>> = HashMap::new();
        for &member in &members {
            for key in folded[member].iter().flatten() {
                holders.entry(key).or_default().insert(member);
            }
        }
        let member_ids: HashSet<_> = members
            .iter()
            .flat_map(|&m| self.papers[m].citation_ids())
            .collect();
        let member_prints: HashSet<&str> = members
            .iter()
            .flat_map(|&m| self.papers[m].files.iter())
            .filter_map(|file| file.fingerprint.as_deref())
            .collect();

        struct Found {
            index: usize,
            cites: u32,
            cited_by: u32,
            shared: u32,
            linked: Vec<usize>,
            cited: Vec<usize>,
        }
        let mut found: Vec<Found> = Vec::new();
        for (index, paper) in self.papers.iter().enumerate() {
            if members.contains(&index) || !paper.is_paper() {
                continue;
            }
            let same_work = paper
                .citation_ids()
                .iter()
                .any(|id| member_ids.contains(id))
                || paper
                    .files
                    .iter()
                    .filter_map(|file| file.fingerprint.as_deref())
                    .any(|print| member_prints.contains(print));
            if same_work {
                continue;
            }
            let cites: Vec<usize> = cites_of[index]
                .iter()
                .copied()
                .filter(|cited| members.contains(cited))
                .collect();
            let cited_by: Vec<usize> = members
                .iter()
                .copied()
                .filter(|&member| cites_of[member].contains(&index))
                .collect();
            let mut shared = 0u32;
            let mut shared_with: HashMap<usize, u32> = HashMap::new();
            for work in &folded[index] {
                let is_citation = work
                    .iter()
                    .filter_map(|key| resolved(key))
                    .any(|cited| cited == index || members.contains(&cited));
                if is_citation {
                    continue;
                }
                let with: HashSet<usize> = work
                    .iter()
                    .filter_map(|key| holders.get(key))
                    .flatten()
                    .copied()
                    .collect();
                if with.is_empty() {
                    continue;
                }
                shared += 1;
                for member in with {
                    *shared_with.entry(member).or_default() += 1;
                }
            }
            let (n_cites, n_cited_by) = (cites.len() as u32, cited_by.len() as u32);
            if !ties(n_cites, n_cited_by, shared) {
                continue;
            }
            let cited = cites.clone();
            let mut linked: Vec<usize> = cites.into_iter().chain(cited_by).collect();
            if linked.is_empty() {
                let mut most: Vec<(usize, u32)> = shared_with.into_iter().collect();
                most.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                linked = most.into_iter().take(MAX_LINKED).map(|(m, _)| m).collect();
            }
            linked.sort_unstable();
            linked.dedup();
            found.push(Found {
                index,
                cites: n_cites,
                cited_by: n_cited_by,
                shared,
                linked,
                cited,
            });
        }
        let score = |f: &Found| strength(f.cites, f.cited_by, f.shared);
        found.sort_by(|a, b| {
            score(b)
                .cmp(&score(a))
                .then_with(|| self.papers[a.index].id.cmp(&self.papers[b.index].id))
        });
        found.truncate(MAX_ITEM_SUGGESTIONS);
        Ok(found
            .iter()
            .filter_map(|f| {
                let row = self.rows_in_list_order(vec![&self.papers[f.index]]).pop()?;
                let ids = |list: &[usize]| -> Vec<String> {
                    self.in_list_order(list.iter().map(|&m| &self.papers[m]).collect())
                        .into_iter()
                        .map(|paper| paper.id.clone())
                        .collect()
                };
                Some(ItemSuggestionDto {
                    row,
                    score: score(f) as f32,
                    cites: f.cites,
                    cited_by: f.cited_by,
                    shared_refs: f.shared,
                    reason: item_reason(f.cites, f.cited_by, f.shared),
                    linked: ids(&f.linked),
                    cited: ids(&f.cited),
                })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::types::CitationIdDto::{self, Doi};
    use crate::library::papers::PaperRecord;
    use crate::library::references::{stored_refs, ProvidedRef};
    use crate::library::tests::indexed_entry;
    use crate::library::types::{MetaField, MetaSource, PaperFile};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    fn store() -> PaperStore {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = PaperStore::load(dir.path().to_path_buf());
        std::mem::forget(dir);
        store
    }

    /// A paper with one file at `/l/<name>.pdf` and DOI `10.1/<name>`.
    fn add(store: &mut PaperStore, name: &str) -> String {
        let mut paper = PaperRecord::new();
        paper.meta.title = Some(MetaField {
            value: format!("Library paper {name} on some topic"),
            source: MetaSource::Crossref,
        });
        paper.ids.doi = Some(format!("10.1/{name}"));
        paper.files.push(PaperFile {
            path: format!("/l/{name}.pdf"),
            name: format!("{name}.pdf"),
            size: 1,
            mtime_ms: 1,
            fingerprint: Some(name.to_owned()),
            missing: false,
            ..Default::default()
        });
        paper.cite_key = name.to_owned();
        let id = paper.id.clone();
        store.papers.push(paper);
        id
    }

    fn entry(name: &str, cites: &[&str]) -> LibraryEntry {
        let mut entry = indexed_entry(Path::new(&format!("/l/{name}.pdf")), 1, 1);
        entry.fingerprint = Some(name.to_owned());
        entry.cites = Some(
            cites
                .iter()
                .map(|doi| Doi((*doi).to_owned()))
                .collect::<Vec<CitationIdDto>>(),
        );
        entry
    }

    fn list(refs: &mut DocRefs, name: &str, texts: &[&str]) {
        let provided: Vec<ProvidedRef> = texts
            .iter()
            .map(|text| ProvidedRef {
                label: None,
                text: (*text).to_owned(),
                year: Some(2001),
            })
            .collect();
        refs.insert(
            PathBuf::from(format!("/l/{name}.pdf")),
            Arc::new(stored_refs(&provided, None, None)),
        );
    }

    fn project(store: &mut PaperStore, name: &str, members: &[&String]) -> String {
        let id = store.create_project(name).unwrap().id;
        for member in members {
            store.set_membership(member, &id, true).unwrap();
        }
        id
    }

    const SHARED_TEXT: &str =
        "J. Doe and R. Roe, A rather long title about a work nobody here has, J. Phys. A 12, 345 (2001).";

    #[test]
    fn projects_are_suggested_by_citations_and_shared_references() {
        let mut store = store();
        let t = add(&mut store, "t");
        let a1 = add(&mut store, "a1");
        let b1 = add(&mut store, "b1");
        let b2 = add(&mut store, "b2");
        let c: Vec<String> = (1..=4).map(|i| add(&mut store, &format!("c{i}"))).collect();
        let d1 = add(&mut store, "d1");
        let e1 = add(&mut store, "e1");
        let f: Vec<String> = (1..=9).map(|i| add(&mut store, &format!("f{i}"))).collect();

        let a = project(&mut store, "A", &[&a1]);
        let b = project(&mut store, "B", &[&b1, &b2]);
        let cp = project(&mut store, "C", &c.iter().collect::<Vec<_>>());
        let d = project(&mut store, "D", &[&t, &d1]);
        let e = project(&mut store, "E", &[&e1]);
        let fp = project(&mut store, "F", &f.iter().collect::<Vec<_>>());

        let entries = vec![
            // t cites a1, c1 and d1, and three works outside the library,
            // one of them only by its reference text.
            entry(
                "t",
                &[
                    "10.1/a1", "10.1/c1", "10.1/d1", "10.9/r1", "10.9/r2", "10.9/r4",
                ],
            ),
            entry("b1", &["10.9/r1", "10.9/r2"]),
            entry("b2", &[]),
            // E shares two references: below the threshold.
            entry("e1", &["10.9/r1", "10.9/r4"]),
            // f1 cites t.
            entry("f1", &["10.1/t"]),
        ];
        let mut refs = DocRefs::new();
        list(&mut refs, "t", &[SHARED_TEXT]);
        list(&mut refs, "b2", &[SHARED_TEXT]);
        let network = NetworkEdges::default();

        let got = store.suggest_projects(&t, &entries, &refs, &network);
        let ids: Vec<&str> = got.iter().map(|s| s.project_id.as_str()).collect();
        // B: 3 shared / sqrt(2) = 2.12; A: 2 / 1; C: 2 / sqrt(4) = 1;
        // F: 2 / sqrt(9), fourth, cut.
        assert_eq!(ids, [b.as_str(), a.as_str(), cp.as_str()]);
        assert!(!ids.contains(&d.as_str()), "already in D");
        assert!(!ids.contains(&e.as_str()), "two shared references only");
        assert!(!ids.contains(&fp.as_str()), "at most three");

        assert_eq!(
            (got[0].cites, got[0].cited_by, got[0].shared_refs),
            (0, 0, 3)
        );
        assert_eq!(got[0].name, "B");
        assert_eq!(got[0].reason, "shares 3 references with it");
        assert!((got[0].score - 3.0 / 2f32.sqrt()).abs() < 1e-4);
        assert_eq!(
            (got[1].cites, got[1].cited_by, got[1].shared_refs),
            (1, 0, 0)
        );
        assert_eq!(got[1].reason, "cites 1 paper in it");
        assert!((got[1].score - 2.0).abs() < 1e-4);
        assert!((got[2].score - 1.0).abs() < 1e-4, "normalized by size");

        // Without C and A, F's citation shows: cited by one member.
        store.set_membership(&t, &a, true).unwrap();
        store.delete_project(&cp).unwrap();
        let got = store.suggest_projects(&t, &entries, &refs, &network);
        let ids: Vec<&str> = got.iter().map(|s| s.project_id.as_str()).collect();
        assert_eq!(ids, [b.as_str(), fp.as_str()]);
        assert_eq!(got[1].reason, "cited by 1 paper in it");

        assert!(store
            .suggest_projects("nope", &entries, &refs, &network)
            .is_empty());
    }

    #[test]
    fn a_project_is_offered_the_items_tied_to_its_members() {
        let mut store = store();
        let m1 = add(&mut store, "m1");
        let m2 = add(&mut store, "m2");
        // Cites both members.
        let x = add(&mut store, "x");
        // Cited by m1.
        let y = add(&mut store, "y");
        // Shares three references with m2, cites nobody here.
        let z = add(&mut store, "z");
        // Shares two references: below the threshold.
        let w = add(&mut store, "w");
        // m1's work under a second record: same DOI.
        let dup = add(&mut store, "dup");
        store.papers.last_mut().unwrap().ids.doi = Some("10.1/m1".into());
        // Not a paper.
        let other = add(&mut store, "other");
        store.papers.last_mut().unwrap().paper_override = Some(false);
        // Cites x only: nothing in the project.
        let v = add(&mut store, "v");
        let p = project(&mut store, "P", &[&m1, &m2]);

        let entries = vec![
            entry("m1", &["10.1/y", "10.9/r9"]),
            entry("m2", &["10.9/r1", "10.9/r2", "10.9/r3"]),
            entry("x", &["10.1/m1", "10.1/m2", "10.9/r1"]),
            entry("y", &[]),
            entry("z", &["10.9/r1", "10.9/r2", "10.9/r3"]),
            entry("w", &["10.9/r1", "10.9/r2"]),
            entry("dup", &["10.1/m2"]),
            entry("other", &["10.1/m1"]),
            entry("v", &["10.1/x"]),
        ];
        let refs = DocRefs::new();
        let network = NetworkEdges::default();

        let got = store.suggest_items(&p, &entries, &refs, &network).unwrap();
        let ids: Vec<&str> = got.iter().map(|s| s.row.id.as_str()).collect();
        // x: 2 * 2 + 1 = 5; z: 3; y: 2. Neither a member, w, the duplicate,
        // the non-paper nor v.
        assert_eq!(ids, [x.as_str(), z.as_str(), y.as_str()]);
        assert!(!ids.contains(&w.as_str()));
        assert!(!ids.contains(&dup.as_str()));
        assert!(!ids.contains(&other.as_str()));
        assert!(!ids.contains(&v.as_str()));

        assert_eq!(
            (got[0].cites, got[0].cited_by, got[0].shared_refs),
            (2, 0, 1)
        );
        assert_eq!(got[0].reason, "cites 2 members, shares 1 reference");
        assert_eq!(got[0].linked, [m1.clone(), m2.clone()]);
        assert_eq!(got[0].cited, [m1.clone(), m2.clone()]);
        assert!((got[0].score - 5.0).abs() < 1e-4);
        assert_eq!(got[1].reason, "shares 3 references");
        assert_eq!(got[1].linked, [m2.as_str()], "the member it shares with");
        assert_eq!(got[2].reason, "cited by 1 member");
        assert_eq!(got[2].linked, [m1.as_str()]);
        assert!(got[2].cited.is_empty(), "m1 cites it, not the other way");

        // Filed, it is no longer offered.
        store.set_membership(&x, &p, true).unwrap();
        let got = store.suggest_items(&p, &entries, &refs, &network).unwrap();
        assert!(got.iter().all(|s| s.row.id != x));
        // ... and v, citing it, now is.
        assert!(got.iter().any(|s| s.row.id == v));

        let empty = project(&mut store, "Empty", &[]);
        assert!(store
            .suggest_items(&empty, &entries, &refs, &network)
            .unwrap()
            .is_empty());
        assert!(store
            .suggest_items("nope", &entries, &refs, &network)
            .is_err());
    }

    #[test]
    fn the_item_reason_names_members() {
        assert_eq!(
            item_reason(1, 2, 4),
            "cites 1 member, cited by 2 members, shares 4 references"
        );
    }

    #[test]
    fn the_reason_is_plain_words() {
        assert_eq!(
            reason(2, 1, 4),
            "cites 2 papers in it, cited by 1 paper in it, shares 4 references with it"
        );
        assert_eq!(reason(0, 0, 1), "shares 1 reference with it");
    }
}
