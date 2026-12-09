// Operaciones git vía CLI (mismo enfoque que GitHub Desktop: sin libgit2).
// Todo bloquea: solo desde hilos de fondo.
use std::path::Path;
use std::process::Command;

/// Máx. bytes de un diff mostrados en la UI (los gigantes cortan el render).
const DIFF_CAP: usize = 200_000;

fn git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("git no ejecutable: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            err
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
}

/// `git log --pretty=format:%h\t%s`.
pub fn parse_log(out: &str) -> Vec<Commit> {
    out.lines()
        .filter_map(|l| {
            let (hash, subject) = l.split_once('\t')?;
            Some(Commit {
                hash: hash.to_string(),
                subject: subject.to_string(),
            })
        })
        .collect()
}

pub fn log(path: &str, n: u32) -> Result<Vec<Commit>, String> {
    let out = git(
        Path::new(path),
        &["log", &format!("-n{n}"), "--pretty=format:%h\t%s", "--no-color"],
    )?;
    Ok(parse_log(&out))
}

/// Diff de un commit, con tope de bytes.
pub fn show(path: &str, hash: &str) -> Result<String, String> {
    let mut s = git(
        Path::new(path),
        &["show", "--no-color", "--stat", "--patch", hash],
    )?;
    if s.len() > DIFF_CAP {
        s.truncate(DIFF_CAP);
        s.push_str("\n… (diff cortado)");
    }
    Ok(s)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    pub name: String,
    pub current: bool,
    /// p. ej. "[ahead 1, behind 2]" o vacío.
    pub track: String,
}

/// `git branch --all --format='%(refname:short)|%(HEAD)|%(upstream:track)'`.
pub fn parse_branches(out: &str) -> Vec<Branch> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '|');
            let name = it.next()?.trim().to_string();
            if name.is_empty() {
                return None;
            }
            let current = it.next().unwrap_or("").trim() == "*";
            let track = it.next().unwrap_or("").trim().to_string();
            Some(Branch {
                name,
                current,
                track,
            })
        })
        .collect()
}

pub fn branches(path: &str) -> Result<Vec<Branch>, String> {
    let out = git(
        Path::new(path),
        &[
            "branch",
            "--all",
            "--no-color",
            "--format=%(refname:short)|%(HEAD)|%(upstream:track)",
        ],
    )?;
    Ok(parse_branches(&out))
}

/// Si hay cambios staged, commitea solo esos; si no, todos (add -A).
pub fn commit(path: &str, msg: &str) -> Result<String, String> {
    let cwd = Path::new(path);
    let staged = git(cwd, &["diff", "--cached", "--name-only"])?;
    if staged.trim().is_empty() {
        git(cwd, &["add", "-A"])?;
    }
    git(cwd, &["commit", "-m", msg])
}

/// Push; si la rama no tiene upstream, la publica con -u origin HEAD.
pub fn push(path: &str) -> Result<String, String> {
    let cwd = Path::new(path);
    match git(cwd, &["push"]) {
        Ok(o) => Ok(o),
        Err(e) if e.contains("no upstream") || e.contains("has no upstream") => {
            git(cwd, &["push", "-u", "origin", "HEAD"])
        }
        Err(e) => Err(e),
    }
}

pub fn fetch(path: &str) -> Result<String, String> {
    git(Path::new(path), &["fetch", "--all", "--prune"])
}

/// Solo fast-forward (misma garantía que repos::pull).
pub fn pull(path: &str) -> Result<String, String> {
    git(Path::new(path), &["pull", "--ff-only"])
}

pub fn checkout(path: &str, branch: &str) -> Result<String, String> {
    git(Path::new(path), &["checkout", branch])
}

pub fn create_branch(path: &str, name: &str) -> Result<String, String> {
    git(Path::new(path), &["checkout", "-b", name])
}

/// Irreversible: reset --hard + clean -fd. La UI exige confirmación.
pub fn discard(path: &str) -> Result<String, String> {
    let cwd = Path::new(path);
    git(cwd, &["reset", "--hard", "HEAD"])?;
    git(cwd, &["clean", "-fd"])
}

pub fn clone(url: &str, dest: &str) -> Result<String, String> {
    let out = Command::new("git")
        .args(["clone", url, dest])
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("git no ejecutable: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(format!("clonado en {dest}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn run(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("LC_ALL", "C")
            .output()
            .expect("git disponible");
        assert!(
            out.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Repo temporal con 2 commits, dirty y rama feature.
    fn fixture() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "isla-gitops-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        run(&dir, &["init", "-b", "main"]);
        run(&dir, &["config", "user.email", "t@test"]);
        run(&dir, &["config", "user.name", "t"]);
        fs::write(dir.join("a.txt"), "uno\n").unwrap();
        run(&dir, &["add", "."]);
        run(&dir, &["commit", "-m", "init"]);
        fs::write(dir.join("a.txt"), "dos\n").unwrap();
        run(&dir, &["commit", "-am", "segundo"]);
        dir
    }

    fn s(p: &std::path::Path) -> &str {
        p.to_str().unwrap()
    }

    #[test]
    fn parses_log_and_branches() {
        let log = parse_log("abc123\tHola mundo\ndef456\tOtro cambio\n");
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].hash, "abc123");
        assert_eq!(log[1].subject, "Otro cambio");

        let br = parse_branches("* main|*|\n  feature| |[ahead 1]\n  origin/main||\n");
        assert_eq!(br.len(), 3);
        assert!(br[0].current);
        assert_eq!(br[1].track, "[ahead 1]");
        assert!(!br[2].current);
        assert_eq!(br[2].name, "origin/main");
    }

    #[test]
    fn log_lists_real_commits() {
        let dir = fixture();
        let got = log(s(&dir), 10).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].subject, "segundo");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn commit_stages_all_and_cleans() {
        let dir = fixture();
        fs::write(dir.join("b.txt"), "nuevo\n").unwrap();
        let out = commit(s(&dir), "agrega b").unwrap();
        assert!(out.contains("agrega b"));
        let st = git(&dir, &["status", "--porcelain"]).unwrap();
        assert!(st.trim().is_empty(), "repo limpio tras commit: {st}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn branch_lifecycle_and_diff() {
        let dir = fixture();
        create_branch(s(&dir), "rama-x").unwrap();
        let br = branches(s(&dir)).unwrap();
        let cur = br.iter().find(|b| b.current).unwrap();
        assert_eq!(cur.name, "rama-x");
        checkout(s(&dir), "main").unwrap();
        fs::write(dir.join("a.txt"), "tres\n").unwrap();
        let c = commit(s(&dir), "cambio").unwrap();
        assert!(c.contains("cambio"));
        let d = show(s(&dir), "HEAD").unwrap();
        assert!(d.contains("+tres"), "diff con el cambio: {d}");
        assert!(d.len() <= DIFF_CAP + 32);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn discard_removes_changes() {
        let dir = fixture();
        fs::write(dir.join("a.txt"), "estropeado\n").unwrap();
        fs::write(dir.join("nuevo.txt"), "x\n").unwrap();
        discard(s(&dir)).unwrap();
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "dos\n");
        assert!(!dir.join("nuevo.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn push_pull_roundtrip_and_clone() {
        let base = std::env::temp_dir().join(format!("isla-remote-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let bare = base.join("remote.git");
        run(&base, &["init", "--bare", "-b", "main", bare.to_str().unwrap()]);

        let src = fixture();
        run(&src, &["remote", "add", "origin", bare.to_str().unwrap()]);
        push(s(&src)).unwrap();

        let dst = base.join("clone");
        clone(bare.to_str().unwrap(), dst.to_str().unwrap()).unwrap();
        fs::write(src.join("c.txt"), "c\n").unwrap();
        run(&src, &["add", "."]);
        run(&src, &["commit", "-m", "tercero"]);
        push(s(&src)).unwrap();
        pull(s(&dst)).unwrap();
        assert!(dst.join("c.txt").exists(), "pull trae el commit");

        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&src);
    }
}
