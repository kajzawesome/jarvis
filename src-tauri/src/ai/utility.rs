//! Extra voice utilities that aren't a widget: git repo status and
//! "look at my screen" (plus any personal integrations).
use anyhow::{anyhow, Result};
use serde_json::json;
use std::path::{Path, PathBuf};

// ------------------------------------------------------------------ repos

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Git repos Jarvis knows about: VS Code's recent folders, the Jarvis home,
/// and anything with a .git up to two levels under the usual code folders.
fn known_repos() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if p.join(".git").exists() && !out.iter().any(|o| o == &p) {
            out.push(p);
        }
    };
    for f in crate::nodes::dev_workspace::known_vscode_folders() {
        add(PathBuf::from(f));
    }
    add(crate::util::home().to_path_buf());
    let user = PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default());
    let roots = [
        user.clone(),
        user.join("Desktop"),
        user.join("Documents"),
        user.join("Documents").join("GitHub"),
        user.join("source").join("repos"),
        user.join("repos"),
        user.join("projects"),
        user.join("Projects"),
        user.join("code"),
        user.join("dev"),
        user.join("src"),
    ];
    for root in roots {
        for e in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let p = e.path();
            if !p.is_dir() || e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            add(p.clone());
            for e2 in std::fs::read_dir(&p).into_iter().flatten().flatten().take(200) {
                let p2 = e2.path();
                if p2.is_dir() && !e2.file_name().to_string_lossy().starts_with('.') {
                    add(p2);
                }
            }
        }
    }
    out
}

async fn git(repo: &Path, args: &[&str]) -> Option<String> {
    crate::util::run("git", args, Some(repo), 6000).await.ok().map(|s| s.trim_end().to_string())
}

pub async fn repo_status(query: &str) -> Result<String> {
    let repos = tokio::task::spawn_blocking(known_repos).await?;
    let q = norm(query);
    let name_of = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // exact name, then prefix, then substring - shortest name wins ties
    let mut hits: Vec<&PathBuf> = repos.iter().filter(|p| norm(&name_of(p)) == q).collect();
    if hits.is_empty() {
        hits = repos.iter().filter(|p| norm(&name_of(p)).starts_with(&q) || norm(&p.to_string_lossy()).ends_with(&q)).collect();
    }
    if hits.is_empty() {
        hits = repos.iter().filter(|p| !q.is_empty() && norm(&name_of(p)).contains(&q)).collect();
    }
    hits.sort_by_key(|p| name_of(p).len());
    let Some(repo) = hits.first() else {
        let names: Vec<String> = repos.iter().map(name_of).collect();
        return Err(anyhow!("no git repo matching \"{query}\". Known repos: {}", names.join(", ")));
    };
    let repo = repo.as_path();
    let (branch, porcelain, last, remote, counts, stash) = tokio::join!(
        git(repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        git(repo, &["status", "--porcelain"]),
        git(repo, &["log", "-1", "--format=%s|%cr|%an"]),
        git(repo, &["remote", "get-url", "origin"]),
        git(repo, &["rev-list", "--left-right", "--count", "HEAD...@{u}"]),
        git(repo, &["stash", "list"]),
    );
    let changes: Vec<String> = porcelain.unwrap_or_default().lines().filter(|l| !l.trim().is_empty()).map(|l| l.to_string()).collect();
    let (staged, untracked) = (
        changes.iter().filter(|l| !l.starts_with(' ') && !l.starts_with('?')).count(),
        changes.iter().filter(|l| l.starts_with("??")).count(),
    );
    let n: Vec<i64> = counts.unwrap_or_default().split_whitespace().filter_map(|x| x.parse().ok()).collect();
    let last = last.unwrap_or_default();
    let mut lp = last.splitn(3, '|');
    Ok(json!({
        "repo": name_of(&repo.to_path_buf()),
        "path": repo.display().to_string(),
        "branch": branch,
        "uncommittedChanges": changes.len(),
        "staged": staged,
        "untracked": untracked,
        "changedFiles": changes.iter().take(8).map(|l| l.get(3..).unwrap_or(l).to_string()).collect::<Vec<_>>(),
        "aheadOfRemote": n.first(), "behindRemote": n.get(1),
        "hasUpstream": !n.is_empty(),
        "lastCommit": { "subject": lp.next(), "when": lp.next(), "author": lp.next() },
        "stashes": stash.map(|s| s.lines().count()).unwrap_or(0),
        "remote": remote,
    })
    .to_string())
}

// ------------------------------------------------------------------ screen

const SHOT_PS: &str = r#"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public class JFg {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][JFg]::SetProcessDPIAware()
$h = [JFg]::GetForegroundWindow()
$r = New-Object JFg+R
[void][JFg]::GetWindowRect($h, [ref]$r)
$sb = New-Object System.Text.StringBuilder 512
[void][JFg]::GetWindowText($h, $sb, 512)
$w = $r.Rt - $r.L; $hgt = $r.B - $r.T
if ($w -lt 200 -or $hgt -lt 150) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $r.L = $b.X; $r.T = $b.Y; $w = $b.Width; $hgt = $b.Height
}
$bmp = New-Object System.Drawing.Bitmap $w, $hgt
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
$scale = [Math]::Min(1.0, 1568.0 / [Math]::Max($w, $hgt))
$out = $bmp
if ($scale -lt 1.0) { $out = New-Object System.Drawing.Bitmap $bmp, ([int]($w * $scale)), ([int]($hgt * $scale)) }
$ms = New-Object System.IO.MemoryStream
$out.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
Write-Output $sb.ToString()
Write-Output ([Convert]::ToBase64String($ms.ToArray()))
"#;

/// Screenshot of the window the user is looking at (Jarvis's own windows
/// never take focus, so that's their app), scaled to <=1568px. Returns
/// (window title, base64 PNG).
pub async fn screenshot() -> Result<(String, String)> {
    let out = crate::util::powershell(SHOT_PS, 20_000).await?;
    let mut lines = out.lines().filter(|l| !l.trim().is_empty());
    let (title, b64) = match (lines.next(), lines.next()) {
        (Some(b64), None) => (String::new(), b64.trim().to_string()),
        (Some(t), Some(b)) => (t.trim().to_string(), b.trim().to_string()),
        _ => return Err(anyhow!("screen capture failed")),
    };
    if b64.len() < 100 {
        return Err(anyhow!("screen capture failed"));
    }
    Ok((title, b64))
}
