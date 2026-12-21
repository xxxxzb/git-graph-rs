//! Git Graph RS — 原生 macOS GPUI 桌面应用入口。

mod app_view;
mod diff_parser;
mod graph_canvas;
mod modals;
mod motion_fx;
#[cfg(all(test, feature = "render-bench"))]
mod render_bench;
mod repo_tab;
mod state;
mod theme_presets;
mod ui_details;
mod ui_graph;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use anyhow::{Context as _, Result};
use ely_core::theme::{Mode, Theme};
use gpui::{
    App, AppContext, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, point, px, size,
};

use crate::app_view::{
    CloseActiveTab, FocusSearch, GitGraphApp, OpenRepository, QuitApp, RefreshGraph, ToggleDetails,
    ToggleRestoreLastSession, ToggleTheme, ToggleThemePreset, ZoomIn, ZoomOut, ZoomReset,
};
use crate::state::{PersistedState, load_persisted_state};
use crate::theme_presets::apply_theme_preset;

type LastWindowBounds = Rc<RefCell<Option<WindowBounds>>>;

fn app_menus() -> Vec<Menu> {
    vec![
        Menu {
            name: "Git Graph RS".into(),
            items: vec![MenuItem::action("退出 Git Graph RS", QuitApp)],
            disabled: false,
        },
        Menu {
            name: "文件".into(),
            items: vec![
                MenuItem::action("打开仓库…", OpenRepository),
                MenuItem::action("关闭当前标签", CloseActiveTab),
                MenuItem::separator(),
                MenuItem::action("切换启动时恢复上次会话", ToggleRestoreLastSession),
            ],
            disabled: false,
        },
        Menu {
            name: "视图".into(),
            items: vec![
                MenuItem::action("搜索历史提交…", FocusSearch),
                MenuItem::action("刷新图谱", RefreshGraph),
                MenuItem::action("显示 / 隐藏详情分栏", ToggleDetails),
                MenuItem::separator(),
                MenuItem::action("放大界面", ZoomIn),
                MenuItem::action("缩小界面", ZoomOut),
                MenuItem::action("重置界面缩放", ZoomReset),
                MenuItem::separator(),
                MenuItem::action("切换浅色 / 深色主题", ToggleTheme),
                MenuItem::action("切换配色主题 (默认 / Studio)", ToggleThemePreset),
            ],
            disabled: false,
        },
    ]
}

fn parse_cli_repos() -> Vec<PathBuf> {
    std::env::args_os()
        .skip(1)
        .filter_map(|arg| {
            let s = arg.to_string_lossy();
            if s.starts_with('-') {
                None
            } else {
                Some(PathBuf::from(arg))
            }
        })
        .collect()
}

fn configure_app(cx: &mut App) -> Result<()> {
    ely_core::init(cx).context("初始化 Ely UI 组件库失败")?;
    cx.bind_keys([
        KeyBinding::new("cmd-q", QuitApp, None),
        KeyBinding::new("cmd-o", OpenRepository, Some("GitGraphApp")),
        KeyBinding::new("cmd-w", CloseActiveTab, Some("GitGraphApp")),
        KeyBinding::new("cmd-r", RefreshGraph, Some("GitGraphApp")),
        KeyBinding::new("cmd-j", ToggleDetails, Some("GitGraphApp")),
        KeyBinding::new("cmd-f", FocusSearch, Some("GitGraphApp")),
        KeyBinding::new("cmd-=", ZoomIn, Some("GitGraphApp")),
        KeyBinding::new("cmd-+", ZoomIn, Some("GitGraphApp")),
        KeyBinding::new("cmd--", ZoomOut, Some("GitGraphApp")),
        KeyBinding::new("cmd-0", ZoomReset, Some("GitGraphApp")),
    ]);
    cx.on_action(|_: &QuitApp, cx| cx.quit());
    cx.set_menus(app_menus());
    Ok(())
}

fn apply_persisted_theme(persisted: &PersistedState, cx: &mut App) {
    apply_theme_preset(persisted.theme_preset, cx);
    let mode = if persisted.dark_mode {
        Mode::Dark
    } else {
        Mode::Light
    };
    Theme::set_mode_now(mode, cx);
}

fn main_window_options(bounds: WindowBounds) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(bounds),
        titlebar: Some(TitlebarOptions {
            title: Some("Git Graph RS".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.0), px(16.0))),
        }),
        window_min_size: Some(size(px(980.0), px(640.0))),
        ..Default::default()
    }
}

fn open_main_window(
    initial_repos: Vec<PathBuf>,
    persisted: PersistedState,
    reopened: bool,
    bounds: Option<WindowBounds>,
    last_window_bounds: LastWindowBounds,
    cx: &mut App,
) -> Result<WindowHandle<GitGraphApp>> {
    let bounds = bounds.unwrap_or_else(|| {
        WindowBounds::centered(None, size(px(1520.0), px(960.0)), cx)
    });
    cx.open_window(main_window_options(bounds), move |window, cx| {
        let last_window_bounds = last_window_bounds.clone();
        window.on_window_should_close(cx, move |window, _| {
            *last_window_bounds.borrow_mut() = Some(window.window_bounds());
            true
        });
        if reopened {
            cx.new(|cx| GitGraphApp::new_reopened(persisted, window, cx))
        } else {
            cx.new(|cx| GitGraphApp::new(initial_repos, persisted, window, cx))
        }
    })
    .context("打开主窗口失败")
}

fn launch(
    initial_repos: Vec<PathBuf>,
    last_window_bounds: LastWindowBounds,
    cx: &mut App,
) -> Result<()> {
    configure_app(cx)?;
    let persisted = load_persisted_state();
    apply_persisted_theme(&persisted, cx);
    open_main_window(
        initial_repos,
        persisted,
        false,
        None,
        last_window_bounds,
        cx,
    )?;
    cx.activate(true);
    Ok(())
}

fn reopen_main_window(last_window_bounds: &LastWindowBounds, cx: &mut App) {
    if !cx.windows().is_empty() {
        cx.activate(true);
        return;
    }

    let persisted = load_persisted_state();
    apply_persisted_theme(&persisted, cx);
    let bounds = *last_window_bounds.borrow();
    if let Err(err) = open_main_window(
        Vec::new(),
        persisted,
        true,
        bounds,
        last_window_bounds.clone(),
        cx,
    ) {
        log::error!("failed to reopen main window: {err:#}");
        cx.quit();
        return;
    }
    cx.activate(true);
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let initial_repos = parse_cli_repos();
    let last_window_bounds: LastWindowBounds = Rc::new(RefCell::new(None));
    let reopen_bounds = last_window_bounds.clone();

    let app = gpui_platform::application().with_assets(ely_core::Assets);
    app.on_reopen(move |cx| reopen_main_window(&reopen_bounds, cx));
    app.run(move |cx: &mut App| {
        if let Err(err) = launch(initial_repos, last_window_bounds, cx) {
            log::error!("git-graph-app launch error: {err:#}");
            std::process::exit(1);
        }
    });
}
