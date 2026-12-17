//! Active git worktree dirty-file leases, stale lease pruning, and sibling collision queries.

use std::collections::BTreeSet;

use rusqlite::params;
use tether_core::{BranchLease, SiblingCollision};

use crate::Store;
use crate::error::StoreError;

impl Store {
    /// Inserts or updates the active dirty-file lease for `(project_id, worktree_path)`.
    pub fn upsert_branch_lease(&mut self, lease: &BranchLease) -> Result<(), StoreError> {
        let normalized: Vec<&str> = lease
            .dirty_files
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let dirty_files_json =
            serde_json::to_string(&normalized).map_err(|err| StoreError::Json(err.to_string()))?;

        self.conn()
            .execute(
                "INSERT INTO branch_leases (
                     project_id, worktree_path, branch, dirty_files_json, updated_at
                 )
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(project_id, worktree_path) DO UPDATE SET
                     branch = excluded.branch,
                     dirty_files_json = excluded.dirty_files_json,
                     updated_at = excluded.updated_at",
                params![
                    lease.project_id,
                    lease.worktree_path,
                    lease.branch,
                    dirty_files_json,
                    lease.updated_at,
                ],
            )
            .map_err(StoreError::from_sqlite)?;
        Ok(())
    }

    /// Removes leases whose `updated_at` timestamp is strictly older than `older_than_ts`.
    pub fn prune_stale_leases(&mut self, older_than_ts: i64) -> Result<usize, StoreError> {
        let removed = self
            .conn()
            .execute(
                "DELETE FROM branch_leases WHERE updated_at < ?1",
                params![older_than_ts],
            )
            .map_err(StoreError::from_sqlite)?;
        Ok(removed)
    }

    /// Computes exact non-empty file intersections against active sibling worktrees.
    pub fn find_sibling_collisions(
        &self,
        project_id: &str,
        current_worktree_path: &str,
        current_dirty_files: &[String],
    ) -> Result<Vec<SiblingCollision>, StoreError> {
        if current_dirty_files.is_empty() {
            return Ok(Vec::new());
        }

        let current_set: BTreeSet<&str> = current_dirty_files.iter().map(String::as_str).collect();

        let mut stmt = self
            .conn()
            .prepare(
                "SELECT worktree_path, branch, dirty_files_json
                 FROM branch_leases
                 WHERE project_id = ?1 AND worktree_path != ?2
                 ORDER BY worktree_path ASC",
            )
            .map_err(StoreError::from_sqlite)?;

        let rows = stmt
            .query_map(params![project_id, current_worktree_path], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(StoreError::from_sqlite)?;

        let mut collisions = Vec::new();
        for row in rows {
            let (worktree_path, branch, dirty_json) = row.map_err(StoreError::from_sqlite)?;
            let sibling_files: Vec<String> = serde_json::from_str(&dirty_json)
                .map_err(|err| StoreError::Json(err.to_string()))?;

            let colliding_files: Vec<String> = sibling_files
                .into_iter()
                .filter(|file| current_set.contains(file.as_str()))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();

            if !colliding_files.is_empty() {
                collisions.push(SiblingCollision {
                    worktree_path,
                    branch,
                    colliding_files,
                });
            }
        }

        Ok(collisions)
    }
}

#[cfg(test)]
mod tests {
    use tether_core::Project;

    use super::*;
    use crate::test_support::TempDir;

    fn seed_projects(store: &mut Store) -> Result<(), Box<dyn std::error::Error>> {
        for (id, name) in [("proj-1", "tether"), ("proj-2", "other")] {
            store.upsert_project(&Project {
                project_id: id.to_string(),
                name: name.to_string(),
                repo_root: Some(format!("/workspace/{name}/.git")),
                default_branch: "main".to_string(),
                created_at: 100,
            })?;
        }
        Ok(())
    }

    #[test]
    fn find_sibling_collisions_returns_exact_non_empty_intersections()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("leases-collisions")?;
        let mut store = Store::open(dir.path().join("tether.db"))?;
        seed_projects(&mut store)?;

        store.upsert_branch_lease(&BranchLease {
            project_id: "proj-1".to_string(),
            worktree_path: "/workspace/wt-a".to_string(),
            branch: "feat/a".to_string(),
            dirty_files: vec!["src/lib.rs".to_string(), "Cargo.toml".to_string()],
            updated_at: 1_000,
        })?;
        store.upsert_branch_lease(&BranchLease {
            project_id: "proj-1".to_string(),
            worktree_path: "/workspace/wt-b".to_string(),
            branch: "feat/b".to_string(),
            dirty_files: vec![
                "Cargo.toml".to_string(),
                "src/query.rs".to_string(),
                "Cargo.toml".to_string(),
            ],
            updated_at: 1_005,
        })?;
        store.upsert_branch_lease(&BranchLease {
            project_id: "proj-1".to_string(),
            worktree_path: "/workspace/wt-c".to_string(),
            branch: "feat/c".to_string(),
            dirty_files: vec!["README.md".to_string()],
            updated_at: 1_010,
        })?;
        store.upsert_branch_lease(&BranchLease {
            project_id: "proj-2".to_string(),
            worktree_path: "/workspace/other-wt".to_string(),
            branch: "main".to_string(),
            dirty_files: vec!["Cargo.toml".to_string()],
            updated_at: 1_010,
        })?;

        let collisions = store.find_sibling_collisions(
            "proj-1",
            "/workspace/wt-a",
            &["Cargo.toml".to_string(), "src/lib.rs".to_string()],
        )?;
        assert_eq!(
            collisions,
            vec![SiblingCollision {
                worktree_path: "/workspace/wt-b".to_string(),
                branch: "feat/b".to_string(),
                colliding_files: vec!["Cargo.toml".to_string()],
            }]
        );

        let none = store.find_sibling_collisions("proj-1", "/workspace/wt-a", &[])?;
        assert!(none.is_empty());
        Ok(())
    }

    #[test]
    fn prune_stale_leases_removes_only_expired_entries() -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("leases-prune")?;
        let mut store = Store::open(dir.path().join("tether.db"))?;
        seed_projects(&mut store)?;

        store.upsert_branch_lease(&BranchLease {
            project_id: "proj-1".to_string(),
            worktree_path: "/workspace/wt-old".to_string(),
            branch: "feat/old".to_string(),
            dirty_files: vec!["Cargo.toml".to_string()],
            updated_at: 500,
        })?;
        store.upsert_branch_lease(&BranchLease {
            project_id: "proj-1".to_string(),
            worktree_path: "/workspace/wt-fresh".to_string(),
            branch: "feat/fresh".to_string(),
            dirty_files: vec!["Cargo.toml".to_string()],
            updated_at: 1_500,
        })?;

        let pruned = store.prune_stale_leases(1_000)?;
        assert_eq!(pruned, 1);

        let collisions = store.find_sibling_collisions(
            "proj-1",
            "/workspace/wt-current",
            &["Cargo.toml".to_string()],
        )?;
        assert_eq!(collisions.len(), 1);
        assert_eq!(collisions[0].worktree_path, "/workspace/wt-fresh");
        Ok(())
    }
}
