//! `tether link` command handler binding a global session to the current git repository.

use std::path::Path;

use tether_core::{LinkParams, LinkResult};

use crate::client::DaemonClient;
use crate::commands::CommandError;
use crate::repo::discover_worktree;

/// Forwards a `link` RPC to `tetherd` associating `session_id` with the repository at `cwd`.
pub fn run_link(
    client: &DaemonClient,
    cwd: &Path,
    session_id: &str,
) -> Result<LinkResult, CommandError> {
    let worktree = discover_worktree(cwd)?;
    let result = client.link(LinkParams {
        session_id: session_id.to_string(),
        project_id: worktree.project_id,
        worktree_path: Some(worktree.worktree_root.to_string_lossy().into_owned()),
    })?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    use tether_core::{RpcCall, RpcRequest, RpcResponse, decode_frame, encode_frame};

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-cli-link-{prefix}-{}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&path)?;
            Ok(Self { path })
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn run_link_sends_canonical_project_id_and_session_id_over_uds()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("rpc")?;
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo)?;
        let status = Command::new("git")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .arg("-C")
            .arg(&repo)
            .args(["init", "-b", "main"])
            .status()?;
        assert!(status.success());

        let expected = discover_worktree(&repo)?;
        let sock = dir.path().join("tetherd.sock");
        let listener = UnixListener::bind(&sock)?;

        let server = thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok()
                    && let Ok(req) = decode_frame::<RpcRequest>(&line)
                    && let RpcCall::Link(params) = req.call
                    && let Ok(resp) = RpcResponse::ok(
                        req.id,
                        &LinkResult {
                            session_id: params.session_id,
                            project_id: params.project_id,
                            linked: true,
                        },
                    )
                    && let Ok(encoded) = encode_frame(&resp)
                {
                    let mut stream = reader.into_inner();
                    let _ = stream.write_all(encoded.as_bytes());
                    let _ = stream.write_all(b"\n");
                    let _ = stream.flush();
                }
            }
        });

        let client = DaemonClient::new(&sock);
        let result = run_link(&client, &repo, "sess-brainstorm")?;
        assert!(result.linked);
        assert_eq!(result.session_id, "sess-brainstorm");
        assert_eq!(result.project_id, expected.project_id);

        server.join().map_err(|_| "server panicked")?;
        Ok(())
    }
}
