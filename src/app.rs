use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui_image::picker::Picker;
use std::path::PathBuf;
use std::time::Instant;

use crate::git;
use crate::highlight::HighlightAssets;
use crate::model::file_tree::FileTree;
use crate::model::git_panel::{build_git_rows, GitPanelEntry, GitPanelState};
use crate::model::repo_snapshot::RepoSnapshot;
use crate::model::selection::{Selection, WsPath};
use crate::model::workspace::Workspace;
use crate::preview::PreviewCache;
use crate::ui::hit::{HitMap, HitTarget, Pane};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarTab {
    Explorer,
    Git,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Sidebar,
    Preview,
}

pub enum Action {
    None,
    Quit,
    RevealInFinder(PathBuf),
}

pub struct App {
    active_tab: SidebarTab,
    focus: Focus,
    workspace: Workspace,
    selection: Selection,
    hit_map: HitMap,
    file_tree: FileTree,
    preview: PreviewCache,
    highlight: HighlightAssets,
    picker: Picker,
    pub snapshot: Option<RepoSnapshot>,
    pub git_panel: GitPanelState,
    pub preview_viewport_height: usize,
    pub sidebar_viewport_height: usize,
    pub git_list_height: usize,
    last_git_refresh: Instant,
    pub sidebar_pct: u16,
}

impl App {
    pub fn new(workspace: Workspace, file_tree: FileTree, highlight: HighlightAssets, picker: Picker) -> Self {
        let snapshot = if let Workspace::GitRepo { ref repo, .. } = workspace {
            git::load_snapshot(repo).ok()
        } else {
            None
        };

        let mut app = Self {
            active_tab: SidebarTab::Explorer,
            focus: Focus::Sidebar,
            workspace,
            selection: Selection::None,
            hit_map: HitMap::default(),
            file_tree,
            preview: PreviewCache::empty(),
            highlight,
            picker,
            snapshot,
            git_panel: GitPanelState::new(),
            preview_viewport_height: 40,
            sidebar_viewport_height: 40,
            git_list_height: 40,
            last_git_refresh: Instant::now(),
            sidebar_pct: 30,
        };
        app.sync_selection_from_tree();
        app
    }

    pub fn active_tab(&self) -> SidebarTab {
        self.active_tab
    }
    pub fn focus(&self) -> Focus {
        self.focus
    }
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }
    pub fn selection(&self) -> &Selection {
        &self.selection
    }
    pub fn hit_map_mut(&mut self) -> &mut HitMap {
        &mut self.hit_map
    }
    pub fn file_tree(&self) -> &FileTree {
        &self.file_tree
    }
    pub fn file_tree_mut(&mut self) -> &mut FileTree {
        &mut self.file_tree
    }
    pub fn preview(&self) -> &PreviewCache {
        &self.preview
    }
    pub fn preview_mut(&mut self) -> &mut PreviewCache {
        &mut self.preview
    }

    pub fn refresh_snapshot(&mut self) {
        if let Workspace::GitRepo { ref repo, .. } = self.workspace {
            self.snapshot = git::load_snapshot(repo).ok();
        }
        let entries = self.git_entries();
        self.git_panel.rebind_selection(&entries);
        build_git_rows(&entries, &mut self.git_panel);
        self.git_panel.ensure_visible(self.git_list_height);

        if self.active_tab == SidebarTab::Git {
            if entries.is_empty() {
                self.selection = Selection::None;
                self.preview = PreviewCache::empty();
            } else {
                self.sync_git_preview();
            }
        }
    }

    pub fn git_entries(&self) -> Vec<GitPanelEntry> {
        let snap = match &self.snapshot {
            Some(s) => s,
            None => return vec![],
        };
        let mut entries = Vec::new();
        for (path, status) in snap.staged_entries() {
            entries.push(GitPanelEntry {
                path,
                status,
                is_staged: true,
            });
        }
        for (path, status) in snap.unstaged_entries() {
            entries.push(GitPanelEntry {
                path,
                status,
                is_staged: false,
            });
        }
        entries
    }

    fn sync_git_rows_and_visible(&mut self) {
        let entries = self.git_entries();
        build_git_rows(&entries, &mut self.git_panel);
        self.git_panel.ensure_visible(self.git_list_height);
    }

    fn sync_git_preview(&mut self) {
        let entries = self.git_entries();
        if let Some(entry) = entries.get(self.git_panel.selected) {
            let ws_path = match WsPath::new(&entry.path) {
                Ok(p) => p,
                Err(_) => return,
            };
            if let Workspace::GitRepo { ref repo, .. } = self.workspace {
                let diff_result = if entry.is_staged {
                    git::get_staged_diff(repo, &entry.path)
                } else {
                    git::get_diff(repo, &entry.path)
                };
                if let Ok(diff_text) = diff_result {
                    self.selection = Selection::File(ws_path.clone());
                    self.preview.load_diff(&ws_path, &diff_text);
                }
            }
        }
    }

    pub fn set_tab(&mut self, tab: SidebarTab) {
        if tab == SidebarTab::Git && !self.workspace.is_git() {
            return;
        }
        let prev = self.active_tab;
        self.active_tab = tab;
        if prev != tab {
            match tab {
                SidebarTab::Explorer => self.sync_selection_from_tree(),
                SidebarTab::Git => {
                    self.refresh_snapshot();
                    self.sync_git_preview();
                }
            }
        }
    }

    fn sync_selection_from_tree(&mut self) {
        let new_sel = match self.file_tree.selected_ws_path() {
            Some(ws) => Selection::File(ws),
            None => Selection::None,
        };
        if new_sel != self.selection {
            self.selection = new_sel;
        }
        self.file_tree.ensure_visible(self.sidebar_viewport_height);
        self.preview
            .update_file_content(&self.selection, &self.workspace, &self.highlight, &self.picker);
    }

    pub fn select_tree_entry(&mut self, index: usize) {
        if index < self.file_tree.flat.len() {
            self.file_tree.selected = index;
            if self.file_tree.flat[index].kind == crate::model::file_tree::NodeKind::Dir {
                self.file_tree.toggle_selected();
            }
            self.sync_selection_from_tree();
        }
    }

    pub fn select_git_entry(&mut self, index: usize) {
        let entries = self.git_entries();
        if index < entries.len() {
            self.git_panel.selected = index;
            self.git_panel.selected_id =
                Some((entries[index].path.clone(), entries[index].is_staged));
            self.sync_git_rows_and_visible();
            self.sync_git_preview();
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        if key.code == KeyCode::Char('q') && key.modifiers.is_empty() {
            return Action::Quit;
        }

        if key.modifiers.is_empty() {
            match key.code {
                KeyCode::Char('e') => {
                    self.set_tab(SidebarTab::Explorer);
                    return Action::None;
                }
                KeyCode::Char('g') => {
                    self.set_tab(SidebarTab::Git);
                    return Action::None;
                }
                KeyCode::Char('r') => {
                    if let Some(ws_path) = self.selection.ws_path() {
                        let abs = ws_path.to_absolute(self.workspace.root());
                        return Action::RevealInFinder(abs);
                    }
                }
                KeyCode::Char('[') => {
                    self.sidebar_pct = self.sidebar_pct.saturating_sub(5).max(10);
                    return Action::None;
                }
                KeyCode::Char(']') => {
                    self.sidebar_pct = (self.sidebar_pct + 5).min(60);
                    return Action::None;
                }
                _ => {}
            }
        }

        if key.code == KeyCode::Tab {
            self.focus = match self.focus {
                Focus::Sidebar => Focus::Preview,
                Focus::Preview => Focus::Sidebar,
            };
            return Action::None;
        }

        match self.focus {
            Focus::Sidebar => self.handle_sidebar_key(key),
            Focus::Preview => self.handle_preview_key(key),
        }
    }

    fn handle_preview_key(&mut self, key: KeyEvent) -> Action {
        let vh = self.preview_viewport_height;
        match key.code {
            KeyCode::Up => self.preview.scroll_up(1),
            KeyCode::Down => self.preview.scroll_down(1, vh),
            KeyCode::PageUp => self.preview.scroll_up(vh),
            KeyCode::PageDown => self.preview.scroll_down(vh, vh),
            _ => {}
        }
        Action::None
    }

    fn handle_sidebar_key(&mut self, key: KeyEvent) -> Action {
        match self.active_tab {
            SidebarTab::Explorer => match key.code {
                KeyCode::Up => {
                    self.file_tree.move_up();
                    self.sync_selection_from_tree();
                }
                KeyCode::Down => {
                    self.file_tree.move_down();
                    self.sync_selection_from_tree();
                }
                KeyCode::Left => {
                    self.file_tree.collapse_or_parent();
                    self.sync_selection_from_tree();
                }
                KeyCode::Right => {
                    self.file_tree.expand_or_enter();
                    self.sync_selection_from_tree();
                }
                KeyCode::Enter => {
                    self.file_tree.toggle_selected();
                    self.sync_selection_from_tree();
                }
                _ => {}
            },
            SidebarTab::Git => match key.code {
                KeyCode::Up => {
                    if self.git_panel.selected > 0 {
                        self.git_panel.selected -= 1;
                        let entries = self.git_entries();
                        self.git_panel.selected_id = entries
                            .get(self.git_panel.selected)
                            .map(|e| (e.path.clone(), e.is_staged));
                        self.sync_git_rows_and_visible();
                        self.sync_git_preview();
                    }
                }
                KeyCode::Down => {
                    let len = self.git_entries().len();
                    if self.git_panel.selected + 1 < len {
                        self.git_panel.selected += 1;
                        let entries = self.git_entries();
                        self.git_panel.selected_id = entries
                            .get(self.git_panel.selected)
                            .map(|e| (e.path.clone(), e.is_staged));
                        self.sync_git_rows_and_visible();
                        self.sync_git_preview();
                    }
                }
                _ => {}
            },
        }
        Action::None
    }

    pub fn tick(&mut self) {
        let should_refresh = self.last_git_refresh.elapsed().as_secs() >= 2;
        if !should_refresh {
            return;
        }

        // Refresh git snapshot (git workspaces only)
        if self.workspace.is_git() {
            self.refresh_snapshot();
        }

        // Rebuild file tree for all workspaces (picks up new/deleted/renamed files)
        if let Ok(mut new_tree) = crate::files::build_file_tree(self.workspace.root()) {
            let expanded = self.file_tree.expanded_paths();
            let old_selected = self.file_tree.selected_ws_path_raw().map(|s| s.to_string());
            let old_scroll = self.file_tree.scroll_offset;

            new_tree.restore_expanded(&expanded);

            if let Some(ref prev) = old_selected {
                if let Some(idx) = new_tree
                    .flat
                    .iter()
                    .position(|e| e.ws_path == prev.as_str())
                {
                    new_tree.selected = idx;
                }
            }
            new_tree.scroll_offset = old_scroll;
            self.file_tree = new_tree;
            // Only sync selection when on Explorer — Git tab has its own projection
            if self.active_tab == SidebarTab::Explorer {
                self.sync_selection_from_tree();
            }
        }

        self.last_git_refresh = Instant::now();

        // Reload preview if file was modified on disk (mtime check)
        if self.active_tab == SidebarTab::Explorer {
            self.preview.check_file_changed(&self.workspace);
            self.preview
                .update_file_content(&self.selection, &self.workspace, &self.highlight, &self.picker);
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Action {
        let vh = self.preview_viewport_height;
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(target) = self.hit_map.hit_test(mouse.column, mouse.row).cloned() {
                    match target {
                        HitTarget::SidebarTab(tab) => self.set_tab(tab),
                        HitTarget::TreeEntry(index) => self.select_tree_entry(index),
                        HitTarget::GitEntry(index) => self.select_git_entry(index),
                        HitTarget::Pane(Pane::Sidebar) => {
                            self.focus = Focus::Sidebar;
                        }
                        HitTarget::Pane(Pane::Preview) => {
                            self.focus = Focus::Preview;
                        }
                    }
                }
            }
            MouseEventKind::ScrollUp => match self.hit_map.hit_pane(mouse.column, mouse.row) {
                Some(Pane::Sidebar) => match self.active_tab {
                    SidebarTab::Explorer => self.file_tree.scroll_viewport_up(3),
                    SidebarTab::Git => {
                        self.git_panel.scroll_offset =
                            self.git_panel.scroll_offset.saturating_sub(3);
                    }
                },
                _ => self.preview.scroll_up(3),
            },
            MouseEventKind::ScrollDown => match self.hit_map.hit_pane(mouse.column, mouse.row) {
                Some(Pane::Sidebar) => match self.active_tab {
                    SidebarTab::Explorer => {
                        self.file_tree
                            .scroll_viewport_down(3, self.sidebar_viewport_height);
                    }
                    SidebarTab::Git => {
                        let max = self
                            .git_panel
                            .total_rows
                            .saturating_sub(self.git_list_height);
                        self.git_panel.scroll_offset = (self.git_panel.scroll_offset + 3).min(max);
                    }
                },
                _ => self.preview.scroll_down(3, vh),
            },
            _ => {}
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::file_tree::{FileNode, NodeKind};
    use std::path::PathBuf;

    fn plain_dir_app() -> App {
        let ws = Workspace::PlainDir {
            root: PathBuf::from("/tmp/test"),
        };
        let root = FileNode {
            name: "test".into(),
            path: "/tmp/test".into(),
            ws_path: "".into(),
            kind: NodeKind::Dir,
            expanded: true,
            children: vec![],
        };
        App::new(ws, FileTree::new(root), HighlightAssets::new(), Picker::halfblocks())
    }

    fn app_with_file() -> App {
        let ws = Workspace::PlainDir {
            root: PathBuf::from("/tmp/test"),
        };
        let root = FileNode {
            name: "test".into(),
            path: "/tmp/test".into(),
            ws_path: "".into(),
            kind: NodeKind::Dir,
            expanded: true,
            children: vec![FileNode {
                name: "hello.txt".into(),
                path: "/tmp/test/hello.txt".into(),
                ws_path: "hello.txt".into(),
                kind: NodeKind::File,
                expanded: false,
                children: vec![],
            }],
        };
        App::new(ws, FileTree::new(root), HighlightAssets::new(), Picker::halfblocks())
    }

    #[test]
    fn plain_dir_cannot_set_git_tab() {
        let mut app = plain_dir_app();
        app.set_tab(SidebarTab::Git);
        assert_eq!(app.active_tab(), SidebarTab::Explorer);
    }

    #[test]
    fn new_app_starts_on_explorer() {
        let app = plain_dir_app();
        assert_eq!(app.active_tab(), SidebarTab::Explorer);
    }

    #[test]
    fn constructor_syncs_selection_when_first_entry_is_file() {
        let app = app_with_file();
        assert!(app.selection().ws_path().is_some());
        assert_eq!(app.selection().ws_path().unwrap().as_str(), "hello.txt");
    }

    #[test]
    fn git_entries_empty_for_plain_dir() {
        let app = plain_dir_app();
        assert!(app.git_entries().is_empty());
    }

    #[test]
    fn e_key_switches_to_explorer() {
        let mut app = plain_dir_app();
        app.active_tab = SidebarTab::Git;
        app.handle_key(KeyEvent::from(KeyCode::Char('e')));
        assert_eq!(app.active_tab(), SidebarTab::Explorer);
    }

    #[test]
    fn g_key_ignored_for_plain_dir() {
        let mut app = plain_dir_app();
        app.handle_key(KeyEvent::from(KeyCode::Char('g')));
        assert_eq!(app.active_tab(), SidebarTab::Explorer);
    }

    #[test]
    fn r_key_returns_reveal_action() {
        let mut app = app_with_file();
        let action = app.handle_key(KeyEvent::from(KeyCode::Char('r')));
        assert!(matches!(action, Action::RevealInFinder(_)));
    }

    #[test]
    fn r_key_noop_when_no_selection() {
        let mut app = plain_dir_app();
        let action = app.handle_key(KeyEvent::from(KeyCode::Char('r')));
        assert!(matches!(action, Action::None));
    }

    #[test]
    fn bracket_keys_adjust_sidebar_width() {
        let mut app = plain_dir_app();
        assert_eq!(app.sidebar_pct, 30);
        app.handle_key(KeyEvent::from(KeyCode::Char(']')));
        assert_eq!(app.sidebar_pct, 35);
        app.handle_key(KeyEvent::from(KeyCode::Char('[')));
        assert_eq!(app.sidebar_pct, 30);
    }

    #[test]
    fn sidebar_width_clamps_to_bounds() {
        let mut app = plain_dir_app();
        for _ in 0..20 {
            app.handle_key(KeyEvent::from(KeyCode::Char('[')));
        }
        assert_eq!(app.sidebar_pct, 10);
        for _ in 0..20 {
            app.handle_key(KeyEvent::from(KeyCode::Char(']')));
        }
        assert_eq!(app.sidebar_pct, 60);
    }

    #[test]
    fn q_key_quits() {
        let mut app = plain_dir_app();
        let action = app.handle_key(KeyEvent::from(KeyCode::Char('q')));
        assert!(matches!(action, Action::Quit));
    }

    // GitPanelState + PreviewCache tests
    fn make_entries() -> Vec<GitPanelEntry> {
        use crate::model::repo_snapshot::FileStatus;
        vec![
            GitPanelEntry {
                path: "a.rs".into(),
                status: FileStatus::Added,
                is_staged: true,
            },
            GitPanelEntry {
                path: "b.rs".into(),
                status: FileStatus::Modified,
                is_staged: false,
            },
            GitPanelEntry {
                path: "a.rs".into(),
                status: FileStatus::Modified,
                is_staged: false,
            },
        ]
    }

    #[test]
    fn rebind_selection_by_path_and_staged() {
        let entries = make_entries();
        let mut state = GitPanelState::new();
        state.selected = 2;
        state.selected_id = Some(("a.rs".into(), false));
        state.rebind_selection(&entries);
        assert_eq!(state.selected, 2);
    }

    #[test]
    fn rebind_selection_clamps_on_disappear() {
        let entries = make_entries();
        let mut state = GitPanelState::new();
        state.selected = 5;
        state.selected_id = Some(("gone.rs".into(), false));
        state.rebind_selection(&entries);
        assert_eq!(state.selected, 2);
    }

    #[test]
    fn rebind_selection_empty_entries() {
        let mut state = GitPanelState::new();
        state.selected = 3;
        state.selected_id = Some(("a.rs".into(), false));
        state.rebind_selection(&[]);
        assert_eq!(state.selected, 0);
        assert!(state.selected_id.is_none());
    }

    #[test]
    fn git_panel_ensure_visible() {
        let mut state = GitPanelState::new();
        state.selected_row = 10;
        state.ensure_visible(5);
        assert_eq!(state.scroll_offset, 6);
    }

    #[test]
    fn git_panel_clamp_viewport() {
        let mut state = GitPanelState::new();
        state.total_rows = 8;
        state.scroll_offset = 7;
        state.clamp_viewport(5);
        assert_eq!(state.scroll_offset, 3);
    }

    #[test]
    fn build_git_rows_includes_headers() {
        let entries = make_entries();
        let mut state = GitPanelState::new();
        let rows = build_git_rows(&entries, &mut state);
        assert_eq!(rows.len(), 5);
        assert_eq!(state.total_rows, 5);
    }

    #[test]
    fn preview_scroll_clamps() {
        let mut cache = PreviewCache::empty();
        cache.total_lines = 100;
        cache.scroll = 90;
        cache.clamp_scroll(20);
        assert_eq!(cache.scroll, 80);
    }

    #[test]
    fn preview_scroll_down_respects_viewport() {
        let mut cache = PreviewCache::empty();
        cache.total_lines = 50;
        cache.scroll_down(100, 20);
        assert_eq!(cache.scroll, 30);
    }

    #[test]
    fn preview_scroll_up_floors_at_zero() {
        let mut cache = PreviewCache::empty();
        cache.scroll = 3;
        cache.scroll_up(10);
        assert_eq!(cache.scroll, 0);
    }
}
