use std::path::Path;
use std::time::SystemTime;

use ratatui::text::Line;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;

use crate::files;
use crate::highlight::HighlightAssets;
use crate::model::selection::{Selection, WsPath};
use crate::model::workspace::Workspace;

#[derive(Clone, Debug, PartialEq, Eq)]
enum PreviewMode {
    FileContent,
    Diff,
    Image,
}

pub struct DiffRow {
    pub left: Line<'static>,
    pub right: Line<'static>,
}

pub struct PreviewCache {
    cached_for: Option<WsPath>,
    cached_mode: PreviewMode,
    cached_mtime: Option<SystemTime>,
    pub lines: Vec<Line<'static>>,
    pub diff_rows: Vec<DiffRow>,
    pub image_state: Option<StatefulProtocol>,
    pub scroll: usize,
    pub total_lines: usize,
}

impl PreviewCache {
    pub fn empty() -> Self {
        Self {
            cached_for: None,
            cached_mode: PreviewMode::FileContent,
            cached_mtime: None,
            lines: Vec::new(),
            diff_rows: Vec::new(),
            image_state: None,
            scroll: 0,
            total_lines: 0,
        }
    }

    pub fn update_file_content(
        &mut self,
        selection: &Selection,
        workspace: &Workspace,
        assets: &HighlightAssets,
        picker: &Picker,
    ) {
        let current = selection.ws_path();
        let cached = self.cached_for.as_ref();
        if current == cached && self.cached_mode == PreviewMode::FileContent {
            return;
        }
        if current == cached && self.cached_mode == PreviewMode::Image {
            return;
        }
        self.load_file(selection, workspace, assets, picker);
    }

    pub fn load_diff(&mut self, ws_path: &WsPath, diff_text: &str) {
        use crate::theme::Theme as T;
        use ratatui::style::Style;
        use ratatui::text::Span;

        let mut rows: Vec<DiffRow> = Vec::new();
        let mut left_buf: Vec<&str> = Vec::new();
        let mut right_buf: Vec<&str> = Vec::new();

        let flush =
            |left_buf: &mut Vec<&str>, right_buf: &mut Vec<&str>, rows: &mut Vec<DiffRow>| {
                let max_len = left_buf.len().max(right_buf.len());
                for i in 0..max_len {
                    let left = if i < left_buf.len() {
                        Line::from(Span::styled(
                            left_buf[i].to_string(),
                            Style::default().fg(T::RED),
                        ))
                    } else {
                        Line::raw("")
                    };
                    let right = if i < right_buf.len() {
                        Line::from(Span::styled(
                            right_buf[i].to_string(),
                            Style::default().fg(T::GREEN),
                        ))
                    } else {
                        Line::raw("")
                    };
                    rows.push(DiffRow { left, right });
                }
                left_buf.clear();
                right_buf.clear();
            };

        for line in diff_text.lines() {
            if line.starts_with("@@")
                || line.starts_with("===")
                || line.starts_with("diff ")
                || line.starts_with("index ")
                || line.starts_with("---")
                || line.starts_with("+++")
            {
                flush(&mut left_buf, &mut right_buf, &mut rows);
                rows.push(DiffRow {
                    left: Line::from(Span::styled(line.to_string(), Style::default().fg(T::BLUE))),
                    right: Line::raw(""),
                });
            } else if let Some(content) = line.strip_prefix('-') {
                left_buf.push(content);
            } else if let Some(content) = line.strip_prefix('+') {
                right_buf.push(content);
            } else {
                flush(&mut left_buf, &mut right_buf, &mut rows);
                let text = line.strip_prefix(' ').unwrap_or(line);
                rows.push(DiffRow {
                    left: Line::raw(text.to_string()),
                    right: Line::raw(text.to_string()),
                });
            }
        }
        flush(&mut left_buf, &mut right_buf, &mut rows);

        self.total_lines = rows.len();
        self.diff_rows = rows;
        self.lines.clear();
        self.image_state = None;
        self.cached_for = Some(ws_path.clone());
        self.cached_mode = PreviewMode::Diff;
        self.scroll = 0;
    }

    fn load_file(
        &mut self,
        selection: &Selection,
        workspace: &Workspace,
        assets: &HighlightAssets,
        picker: &Picker,
    ) {
        match selection.ws_path() {
            Some(ws_path) => {
                let abs = ws_path.to_absolute(workspace.root());
                if files::is_image(&abs) {
                    self.load_image(ws_path, &abs, picker);
                } else {
                    match files::read_file(&abs) {
                        Ok(content) => {
                            self.image_state = None;
                            self.lines = assets.highlight(&content, ws_path.as_str());
                            self.total_lines = self.lines.len();
                            self.cached_for = Some(ws_path.clone());
                            self.cached_mode = PreviewMode::FileContent;
                            self.cached_mtime =
                                std::fs::metadata(&abs).and_then(|m| m.modified()).ok();
                            self.scroll = 0;
                        }
                        Err(e) => {
                            self.image_state = None;
                            self.lines =
                                vec![Line::raw(format!("Error reading file: {}", e))];
                            self.total_lines = 1;
                            self.cached_for = Some(ws_path.clone());
                            self.cached_mode = PreviewMode::FileContent;
                            self.scroll = 0;
                        }
                    }
                }
            }
            None => {
                *self = Self::empty();
            }
        }
    }

    fn load_image(&mut self, ws_path: &WsPath, abs_path: &Path, picker: &Picker) {
        match image::ImageReader::open(abs_path)
            .map_err(anyhow::Error::from)
            .and_then(|reader| {
                reader
                    .with_guessed_format()
                    .map_err(anyhow::Error::from)
            })
            .and_then(|reader| reader.decode().map_err(anyhow::Error::from))
        {
            Ok(dyn_img) => {
                self.image_state = Some(picker.new_resize_protocol(dyn_img));
                self.lines.clear();
                self.diff_rows.clear();
                self.total_lines = 0;
                self.cached_for = Some(ws_path.clone());
                self.cached_mode = PreviewMode::Image;
                self.scroll = 0;
            }
            Err(e) => {
                self.image_state = None;
                self.lines = vec![Line::raw(format!("Error loading image: {}", e))];
                self.total_lines = 1;
                self.cached_for = Some(ws_path.clone());
                self.cached_mode = PreviewMode::FileContent;
                self.scroll = 0;
            }
        }
    }

    pub fn scroll_up(&mut self, lines: usize) {
        self.scroll = self.scroll.saturating_sub(lines);
    }

    pub fn scroll_down(&mut self, lines: usize, viewport_height: usize) {
        let max = self.total_lines.saturating_sub(viewport_height);
        self.scroll = (self.scroll + lines).min(max);
    }

    pub fn clamp_scroll(&mut self, viewport_height: usize) {
        let max = self.total_lines.saturating_sub(viewport_height);
        if self.scroll > max {
            self.scroll = max;
        }
    }

    pub fn is_diff(&self) -> bool {
        self.cached_mode == PreviewMode::Diff
    }

    pub fn is_image(&self) -> bool {
        self.cached_mode == PreviewMode::Image
    }

    /// Check if the cached file has been modified on disk. If so, invalidate.
    pub fn check_file_changed(&mut self, workspace: &Workspace) {
        if self.cached_mode != PreviewMode::FileContent {
            return;
        }
        if let Some(ref ws_path) = self.cached_for {
            let abs = ws_path.to_absolute(workspace.root());
            let current_mtime = std::fs::metadata(&abs).and_then(|m| m.modified()).ok();
            if current_mtime != self.cached_mtime {
                self.cached_for = None; // invalidate — next update will reload
            }
        }
    }
}
