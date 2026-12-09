// Repos locales vía CLI `git` (igual que GitHub Desktop) y remotos vía `gh`.
// Sin librerías git: solo binarios que el usuario ya tiene.
use std::path::Path;
use std::process::Command;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RepoState {
    pub path: String,
    pub name: String,
    pub branch: String,
    pub ahead: i32,
    pub behind: i32,
    pub is_dirty: bool,
    pub remote_url: Option<String>,
}

fn git(args: &[&str], cwd: &Path) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|e| format!("git no ejecutable: {}", e))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Parser de `git status --porcelain=v2 --branch`.
/// Devuelve (rama, ahead, behind, dirty).
pub fn parse_porcelain_v2(status: &str) -> (String, i32, i32, bool) {
    let mut branch = "HEAD".to_string();
    let mut ahead = 0;
    let mut behind = 0;
    let mut dirty = false;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("# branch.head ") {
            branch = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            for part in rest.split_whitespace() {
                if let Some(n) = part.strip_prefix('+') {
                    ahead = n.parse().unwrap_or(0);
                }
                if let Some(n) = part.strip_prefix('-') {
                    behind = n.parse().unwrap_or(0);
                }
            }
        } else if !line.starts_with('#') && !line.is_empty() {
            dirty = true;
        }
    }
    (branch, ahead, behind, dirty)
}

/// Rutas explícitas + repos encontrados bajo `roots` hasta `depth` niveles.
/// No desciende dentro de un repo (evita submódulos y vendors).
pub fn collect_repo_paths(repos: &[String], roots: &[String], depth: u8) -> Vec<String> {
    fn scan(dir: &Path, depth: u8, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if !p.is_dir() || e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.join(".git").exists() {
                out.push(p.to_string_lossy().to_string());
            } else if depth > 1 {
                scan(&p, depth - 1, out);
            }
        }
    }
    let mut out = repos.to_vec();
    for root in roots {
        scan(Path::new(root), depth.max(1), &mut out);
    }
    out.sort();
    out.dedup();
    out
}

pub fn list_local_repos_from(roots: &[String]) -> Result<Vec<RepoState>, String> {
    let mut states = Vec::new();
    for root in roots {
        let path = Path::new(root);
        if git(&["rev-parse", "--is-inside-work-tree"], path).is_err() {
            continue;
        }
        let status = git(&["status", "--porcelain=v2", "--branch"], path)?;
        let (branch, ahead, behind, is_dirty) = parse_porcelain_v2(&status);
        let remote_url = git(&["remote", "get-url", "origin"], path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| root.clone());
        states.push(RepoState {
            path: root.clone(),
            name,
            branch,
            ahead,
            behind,
            is_dirty,
            remote_url,
        });
    }
    Ok(states)
}

/// Solo fast-forward: nunca crea merges ni toca cambios locales en conflicto.
pub fn pull(path: &str) -> Result<(), String> {
    git(&["pull", "--ff-only"], Path::new(path)).map(|_| ())
}

/// `owner/repo` si el remoto es de GitHub (https, ssh o scp-like).
pub fn github_slug(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let slug = rest.trim_end_matches('/').trim_end_matches(".git");
    (slug.split('/').count() == 2).then(|| slug.to_string())
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Ci {
    #[default]
    None,
    Running,
    Ok,
    Failed,
}

#[derive(Debug, Clone, Default)]
pub struct GhStatus {
    pub prs: Vec<(u32, String)>,
    pub ci: Ci,
}

pub fn parse_prs(out: &str) -> Vec<(u32, String)> {
    out.lines()
        .filter_map(|l| l.split_once('\t'))
        .filter_map(|(n, t)| Some((n.parse().ok()?, t.to_string())))
        .collect()
}

/// Entrada: "<status> <conclusion>" del último workflow run.
pub fn parse_ci(out: &str) -> Ci {
    let mut it = out.split_whitespace();
    match (it.next(), it.next()) {
        (Some("completed"), Some("success" | "skipped" | "neutral")) => Ci::Ok,
        (Some("completed"), Some(_)) => Ci::Failed,
        (Some(_), _) => Ci::Running,
        _ => Ci::None,
    }
}

fn gh(args: &[&str]) -> Result<String, String> {
    let out = Command::new("gh")
        .args(args)
        .output()
        .map_err(|e| format!("gh no ejecutable: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// PRs abiertos + CI del último run de la rama, vía `gh` (auth del usuario).
/// Bloquea (red): llamar fuera del hilo de UI.
pub fn gh_status(slug: &str, branch: &str) -> Result<GhStatus, String> {
    let prs = gh(&[
        "pr", "list", "-R", slug, "--limit", "20", "--json", "number,title",
        "--jq", r#".[] | "\(.number)\t\(.title)""#,
    ])?;
    let ci = gh(&[
        "run", "list", "-R", slug, "-b", branch, "-L", "1", "--json", "status,conclusion",
        "--jq", r#".[0] | "\(.status) \(.conclusion)""#,
    ])
    .unwrap_or_default();
    Ok(GhStatus {
        prs: parse_prs(&prs),
        ci: parse_ci(ci.trim().trim_matches('"')),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn run(args: &[&str], dir: &Path) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git disponible");
        assert!(
            out.status.success(),
            "git {:?} falló: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Repo temporal: 1 commit, luego 1 commit más (ahead=1) y archivo sin commit (dirty).
    fn fixture_repo() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("isla-repo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        run(&["init", "-b", "main"], &dir);
        run(&["config", "user.email", "t@test"], &dir);
        run(&["config", "user.name", "t"], &dir);
        fs::write(dir.join("a.txt"), "uno\n").unwrap();
        run(&["add", "."], &dir);
        run(&["commit", "-m", "init"], &dir);
        fs::write(dir.join("a.txt"), "dos\n").unwrap();
        run(&["commit", "-am", "segundo"], &dir);
        fs::write(dir.join("b.txt"), "sin commit\n").unwrap();
        dir
    }

    #[test]
    fn parses_branch_and_dirty() {
        let status = "# branch.oid abc\n# branch.head main\n# branch.ab +2 -1\n1 .M N... 100644 100644 100644 hash a.txt\n";
        let (branch, ahead, behind, dirty) = parse_porcelain_v2(status);
        assert_eq!(branch, "main");
        assert_eq!(ahead, 2);
        assert_eq!(behind, 1);
        assert!(dirty);
    }

    #[test]
    fn clean_repo_is_not_dirty() {
        let status = "# branch.oid abc\n# branch.head main\n# branch.ab +0 -0\n";
        let (_, _, _, dirty) = parse_porcelain_v2(status);
        assert!(!dirty);
    }

    #[test]
    fn lists_real_git_repo() {
        let dir = fixture_repo();
        let root = dir.to_string_lossy().to_string();
        let got = list_local_repos_from(&[root.clone(), "/no/existe".to_string()]).unwrap();
        assert_eq!(got.len(), 1, "solo rutas que son repos: {:?}", got);
        let r = &got[0];
        assert_eq!(r.branch, "main");
        assert_eq!(r.ahead, 0);
        assert!(r.is_dirty, "archivo b.txt sin commit");
        assert_eq!(r.name, dir.file_name().unwrap().to_string_lossy());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collects_explicit_and_scanned_repos() {
        let base = std::env::temp_dir().join(format!("isla-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("root/a/.git")).unwrap();
        fs::create_dir_all(base.join("root/grupo/b/.git")).unwrap();
        fs::create_dir_all(base.join("root/a/sub/.git")).unwrap(); // dentro de repo: no se baja
        fs::create_dir_all(base.join("suelto/.git")).unwrap();
        let s = |p: &str| base.join(p).to_string_lossy().to_string();

        let mut got = collect_repo_paths(&[s("suelto")], &[s("root")], 1);
        got.sort();
        assert_eq!(got, vec![s("root/a"), s("suelto")]);

        let mut got = collect_repo_paths(&[s("suelto")], &[s("root")], 2);
        got.sort();
        assert_eq!(got, vec![s("root/a"), s("root/grupo/b"), s("suelto")]);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn github_slug_from_remote_urls() {
        assert_eq!(github_slug("https://github.com/o/r.git").as_deref(), Some("o/r"));
        assert_eq!(github_slug("https://github.com/o/r").as_deref(), Some("o/r"));
        assert_eq!(github_slug("git@github.com:o/r.git").as_deref(), Some("o/r"));
        assert_eq!(github_slug("ssh://git@github.com/o/r.git").as_deref(), Some("o/r"));
        assert_eq!(github_slug("https://gitlab.com/o/r.git"), None);
    }

    #[test]
    fn parses_gh_outputs() {
        let prs = parse_prs("12\tArreglar login\n7\tNueva API\n");
        assert_eq!(prs, vec![(12, "Arreglar login".to_string()), (7, "Nueva API".to_string())]);
        assert_eq!(parse_ci("completed success"), Ci::Ok);
        assert_eq!(parse_ci("completed failure"), Ci::Failed);
        assert_eq!(parse_ci("in_progress "), Ci::Running);
        assert_eq!(parse_ci(""), Ci::None);
    }

    #[test]
    fn missing_git_path_is_skipped() {
        let got = list_local_repos_from(&["/no/existe".to_string()]).unwrap();
        assert!(got.is_empty());
    }
}
