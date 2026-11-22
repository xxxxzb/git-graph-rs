//! Headless 渲染与布局基准测试（`cargo test -p git-graph-app --release --features render-bench bench_render_frames -- --ignored --nocapture`）。

use std::sync::Arc;
use std::time::{Duration, Instant};

use ely_core::theme::{Mode, Theme};
use git_graph_core::api::Engine;
use git_graph_core::types::{
    GitAuthor, GitCommit, GitCommitDetails, GitCommitRemote, GitCommitTag, GitFileChange,
    GitFileStatus, GitRepoInfo,
};
use gpui::{ScrollStrategy, TestApp, px, size};

use crate::app_view::GitGraphApp;
use crate::diff_parser::{ParsedDiff, parse_unified_diff};
use crate::repo_tab::{FileDiffContent, FileSection, RepoTabState, SelectedFile};
use crate::state::{PersistedState, ThemePreset, commit_to_node, compute_graph_layout};
use crate::theme_presets::apply_theme_preset;

const TOTAL_COMMITS: usize = 1_500;
const WARMUP_FRAMES: usize = 15;
const MEASURE_FRAMES: usize = 120;

fn synthetic_commits(count: usize) -> Vec<GitCommit> {
    let authors = [
        ("Alice Chen", "alice@example.com"),
        ("Bob Lin", "bob@example.com"),
        ("Carol Wu", "carol@example.com"),
        ("David Zhang", "david@example.com"),
    ];

    let mut commits = Vec::with_capacity(count);
    let base_ts: i64 = 1_760_000_000;

    for i in 0..count {
        let hash = format!("{i:040x}");
        let mut parents = Vec::new();
        if i + 1 < count {
            parents.push(format!("{:040x}", i + 1));
            // 周期性制造 merge commit 与多分支泳道
            if i % 9 == 2 && i + 4 < count {
                parents.push(format!("{:040x}", i + 4));
            }
        }
        let (author, email) = authors[i % authors.len()];
        let heads = match i {
            0 => vec!["main".to_string()],
            5 => vec!["feat/gpui-fast".to_string()],
            18 => vec!["fix/diff-scroll".to_string()],
            _ => Vec::new(),
        };
        let tags = if i % 150 == 10 {
            vec![GitCommitTag {
                name: format!("v0.{}.0", (count - i) / 150),
                annotated: true,
            }]
        } else {
            Vec::new()
        };
        let remotes = if i == 0 || i == 12 {
            vec![GitCommitRemote {
                name: if i == 0 {
                    "origin/main".to_string()
                } else {
                    "origin/release".to_string()
                },
                remote: Some("origin".to_string()),
            }]
        } else {
            Vec::new()
        };

        commits.push(GitCommit {
            hash,
            parents,
            author: author.to_string(),
            email: email.to_string(),
            date: base_ts - (i as i64) * 1800,
            message: format!(
                "feat(graph): optimize lane layout and virtual row rendering #{i:04}"
            ),
            heads,
            tags,
            remotes,
            stash: None,
        });
    }
    commits
}

fn synthetic_details_and_diff(head_hash: &str) -> (GitCommitDetails, FileDiffContent) {
    let file_changes = (0..12)
        .map(|i| GitFileChange {
            old_file_path: format!("crates/app/src/module_{i:02}.rs"),
            new_file_path: format!("crates/app/src/module_{i:02}.rs"),
            kind: if i == 0 {
                GitFileStatus::Added
            } else if i == 11 {
                GitFileStatus::Renamed
            } else {
                GitFileStatus::Modified
            },
            additions: Some(24 + i as u32 * 3),
            deletions: Some(8 + i as u32),
        })
        .collect();

    let details = GitCommitDetails {
        hash: head_hash.to_string(),
        parents: vec![format!("{:040x}", 1)],
        author: "Alice Chen".to_string(),
        author_email: "alice@example.com".to_string(),
        author_date: 1_760_000_000,
        committer: "Alice Chen".to_string(),
        committer_email: "alice@example.com".to_string(),
        committer_date: 1_760_000_000,
        signature: None,
        body: "feat(graph): optimize lane layout and virtual row rendering\n\nSynthetic benchmark commit with multi-file diff payload."
            .to_string(),
        file_changes,
    };

    let mut patch = String::from(
        "diff --git a/crates/app/src/module_01.rs b/crates/app/src/module_01.rs\n\
         index 1111111..2222222 100644\n\
         --- a/crates/app/src/module_01.rs\n\
         +++ b/crates/app/src/module_01.rs\n\
         @@ -1,40 +1,40 @@\n",
    );
    for line in 0..200 {
        match line % 5 {
            0 => patch.push_str(&format!("-    let old_value_{line} = compute_legacy_lane(row, {line});\n")),
            1 => patch.push_str(&format!("+    let new_value_{line} = compute_cached_lane(row, {line});\n")),
            _ => patch.push_str(&format!("     let shared_step_{line} = layout.advance({line});\n")),
        }
    }

    let diff_content = match parse_unified_diff(&patch) {
        ParsedDiff::Text {
            stretches,
            added,
            removed,
        } => FileDiffContent::Text {
            stretches,
            added,
            removed,
        },
        _ => FileDiffContent::Empty,
    };

    (details, diff_content)
}

fn build_synthetic_tab(id: u64) -> (RepoTabState, Vec<String>) {
    let engine = Engine::open(env!("CARGO_MANIFEST_DIR"))
        .expect("workspace directory must be a valid git repository");
    let commits = synthetic_commits(TOTAL_COMMITS);
    let hashes: Vec<String> = commits.iter().map(|c| c.hash.clone()).collect();
    let head_hash = hashes.first().cloned();
    let nodes: Vec<_> = commits.iter().map(commit_to_node).collect();
    let layout = compute_graph_layout(&nodes, head_hash.as_deref(), true);

    let mut tab = RepoTabState::new(id, engine);
    tab.name = "synthetic-bench-repo".to_string();
    tab.info = Some(GitRepoInfo {
        branches: vec![
            "main".to_string(),
            "feat/gpui-fast".to_string(),
            "fix/diff-scroll".to_string(),
        ],
        head: Some("main".to_string()),
        remotes: vec!["origin".to_string()],
        stashes: Vec::new(),
        tags: vec!["v0.1.0".to_string()],
        error: None,
    });
    tab.authors = vec![
        GitAuthor {
            name: "Alice Chen".to_string(),
            email: "alice@example.com".to_string(),
        },
        GitAuthor {
            name: "Bob Lin".to_string(),
            email: "bob@example.com".to_string(),
        },
    ];
    tab.all_commits = commits;
    tab.head_hash = head_hash;
    tab.more_available = true;
    tab.max_commits = TOTAL_COMMITS as u32;
    tab.filtered_indices = (0..TOTAL_COMMITS).collect();
    tab.layout = layout;
    tab.visible_commits_cache = Arc::new(tab.all_commits.clone());
    tab.layout_rows_cache = Arc::new(tab.layout.rows.clone());
    tab.loading_graph = false;

    (tab, hashes)
}

#[derive(Debug)]
struct FrameStats {
    median_ms: f64,
    p95_ms: f64,
    mean_ms: f64,
}

fn summarize(samples: &[Duration]) -> FrameStats {
    let mut ms: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    ms.sort_by(f64::total_cmp);
    let len = ms.len();
    let median_ms = if len % 2 == 1 {
        ms[len / 2]
    } else {
        (ms[len / 2 - 1] + ms[len / 2]) * 0.5
    };
    let p95_idx = ((len as f64) * 0.95).ceil() as usize;
    let p95_ms = ms[p95_idx.saturating_sub(1).min(len - 1)];
    let mean_ms = ms.iter().sum::<f64>() / len as f64;
    FrameStats {
        median_ms,
        p95_ms,
        mean_ms,
    }
}

fn measure_frames(
    window: &mut gpui::TestAppWindow<GitGraphApp>,
    warmup: usize,
    frames: usize,
    mut step: impl FnMut(usize, &mut gpui::TestAppWindow<GitGraphApp>),
) -> FrameStats {
    for i in 0..warmup {
        step(i, window);
        window.draw();
    }
    let mut samples = Vec::with_capacity(frames);
    for i in 0..frames {
        step(warmup + i, window);
        let t0 = Instant::now();
        window.draw();
        samples.push(t0.elapsed());
    }
    summarize(&samples)
}

#[test]
#[ignore]
fn bench_render_frames() {
    let mut text_system_mode = "real_platform_text_system";
    let mut app = match std::panic::catch_unwind(|| gpui_platform::current_platform(true).text_system()) {
        Ok(text_system) => {
            TestApp::with_text_system_and_assets(text_system, Arc::new(ely_core::Assets))
        }
        Err(_) => {
            text_system_mode = "noop_text_system_with_ely_assets";
            TestApp::with_text_system_and_assets(
                Arc::new(gpui::NoopTextSystem::new()),
                Arc::new(ely_core::Assets),
            )
        }
    };

    app.update(|cx| {
        ely_core::init(cx).expect("ely_core::init failed");
        apply_theme_preset(ThemePreset::Default, cx);
        Theme::set_mode_now(Mode::Light, cx);
    });

    let persisted = PersistedState {
        details_open: false,
        ..PersistedState::default()
    };

    let mut window = app.open_window(move |window, cx| {
        GitGraphApp::new(Vec::new(), persisted, window, cx)
    });
    window.simulate_resize(size(px(1520.0), px(960.0)));

    let (tab, hashes) = build_synthetic_tab(1);
    let (details, diff_content) = synthetic_details_and_diff(&hashes[0]);

    window.update(|app, _, cx| {
        app.tabs.push(tab);
        app.active_tab_id = Some(1);
        app.persisted.details_open = false;
        cx.notify();
    });

    // 1. idle_redraw
    let idle = measure_frames(&mut window, WARMUP_FRAMES, MEASURE_FRAMES, |_, _| {});

    // 2. scroll_graph
    let scroll = measure_frames(&mut window, WARMUP_FRAMES, MEASURE_FRAMES, |frame, win| {
        win.update(|app, _, _| {
            if let Some(tab) = app.active_tab_mut() {
                let target = (frame * 2) % 1400;
                tab.graph_scroll.scroll_to_item(target, ScrollStrategy::Top);
            }
        });
    });

    // 3. select_commit
    let select = measure_frames(&mut window, WARMUP_FRAMES, MEASURE_FRAMES, |frame, win| {
        let next_hash = hashes[(frame * 7) % 100].clone();
        win.update(|app, _, cx| {
            if let Some(tab) = app.active_tab_mut() {
                tab.selected_hash = Some(next_hash);
            }
            cx.notify();
        });
    });

    // 4. details_open_scroll
    window.update(|app, _, cx| {
        app.persisted.details_open = true;
        if let Some(tab) = app.active_tab_mut() {
            tab.selected_hash = Some(hashes[0].clone());
            tab.details = Some(Ok(details.clone()));
            tab.selected_file = Some(SelectedFile {
                path: "crates/app/src/module_01.rs".to_string(),
                old_path: "crates/app/src/module_01.rs".to_string(),
                section: FileSection::Committed,
            });
            tab.file_view = Some(Ok(diff_content.clone()));
            tab.loading_details = false;
            tab.loading_diff = false;
        }
        cx.notify();
    });
    let details_scroll = measure_frames(&mut window, 10, MEASURE_FRAMES, |frame, win| {
        win.update(|app, _, _| {
            if let Some(tab) = app.active_tab_mut() {
                let target = (frame * 2) % 1400;
                tab.graph_scroll.scroll_to_item(target, ScrollStrategy::Top);
            }
        });
    });

    let retention_env =
        std::env::var("GPUI_VIEW_RETENTION").unwrap_or_else(|_| "default".to_string());
    println!("=== render_bench summary ===");
    println!(
        "text_system={text_system_mode}, commits={TOTAL_COMMITS}, warmup={WARMUP_FRAMES}, frames={MEASURE_FRAMES}, GPUI_VIEW_RETENTION={retention_env}"
    );
    println!(
        "{:<22} {:>10} {:>10} {:>10}",
        "scenario", "median_ms", "p95_ms", "mean_ms"
    );
    for (name, stats) in [
        ("idle_redraw", idle),
        ("scroll_graph", scroll),
        ("select_commit", select),
        ("details_open_scroll", details_scroll),
    ] {
        println!(
            "{:<22} {:>10.3} {:>10.3} {:>10.3}",
            name, stats.median_ms, stats.p95_ms, stats.mean_ms
        );
    }
}
