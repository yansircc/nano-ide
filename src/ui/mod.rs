use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph, Tabs},
    Frame,
};

use crate::app::{App, Focus, SidebarTab};
use crate::model::file_tree::NodeKind;
use crate::model::git_panel::{build_git_rows, GitRow};
use crate::theme::Theme as T;
use crate::ui::hit::{HitTarget, Pane};

pub mod hit;

pub fn draw(frame: &mut Frame, app: &mut App) {
    app.hit_map_mut().clear();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(frame.area());

    let body = chunks[0];
    let statusbar_rect = chunks[1];

    let body_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(app.sidebar_pct),
            Constraint::Percentage(100 - app.sidebar_pct),
        ])
        .split(body);

    let sidebar_rect = body_chunks[0];
    let preview_rect = body_chunks[1];

    // Register pane-level hit targets FIRST (lowest priority, base layer)
    app.hit_map_mut()
        .push(sidebar_rect, HitTarget::Pane(Pane::Sidebar));
    app.hit_map_mut()
        .push(preview_rect, HitTarget::Pane(Pane::Preview));

    draw_sidebar(frame, app, sidebar_rect);
    draw_preview(frame, app, preview_rect);
    draw_statusbar(frame, app, statusbar_rect);
}

fn draw_sidebar(frame: &mut Frame, app: &mut App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(1)])
        .split(area);

    let tab_area = chunks[0];
    let content_area = chunks[1];

    // Tab bar
    let titles: Vec<Span> = if app.workspace().is_git() {
        vec![Span::raw(" Explorer "), Span::raw(" Git ")]
    } else {
        vec![Span::raw(" Explorer ")]
    };

    let selected_idx = match app.active_tab() {
        SidebarTab::Explorer => 0,
        SidebarTab::Git => 1,
    };

    let tabs = Tabs::new(titles)
        .select(selected_idx)
        .highlight_style(Style::default().fg(T::BLUE));

    frame.render_widget(tabs, tab_area);

    // Register tab hit targets (on top of pane)
    if app.workspace().is_git() {
        // Match ratatui Tabs rendering: each label width + divider
        let explorer_width = " Explorer ".len() as u16 + 1; // +1 for divider
        let git_start = tab_area.x + explorer_width;
        let git_width = tab_area.width.saturating_sub(explorer_width);
        app.hit_map_mut().push(
            Rect::new(tab_area.x, tab_area.y, explorer_width, tab_area.height),
            HitTarget::SidebarTab(SidebarTab::Explorer),
        );
        app.hit_map_mut().push(
            Rect::new(git_start, tab_area.y, git_width, tab_area.height),
            HitTarget::SidebarTab(SidebarTab::Git),
        );
    }

    match app.active_tab() {
        SidebarTab::Explorer => draw_explorer(frame, app, content_area),
        SidebarTab::Git => draw_git_placeholder(frame, app, content_area),
    }
}

fn draw_explorer(frame: &mut Frame, app: &mut App, area: Rect) {
    let focus_style = if matches!(app.focus(), Focus::Sidebar) {
        Style::default().fg(T::BLUE)
    } else {
        Style::default().fg(T::SUBTEXT)
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(focus_style)
        .title(" Explorer ");

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let viewport_height = inner.height as usize;
    // Do NOT call ensure_visible here — it's called after selection-changing actions only
    // Store viewport height and clamp scroll for resize safety
    app.sidebar_viewport_height = viewport_height;
    app.file_tree_mut().clamp_viewport(viewport_height);

    // Collect rendering data (immutable borrow scope)
    let (items, hit_entries): (Vec<ListItem>, Vec<(Rect, usize)>) = {
        let tree = app.file_tree();
        let scroll = tree.scroll_offset;
        let selected = tree.selected;
        let snapshot = app.snapshot.as_ref();

        let items: Vec<ListItem> = tree
            .flat
            .iter()
            .enumerate()
            .skip(scroll)
            .take(viewport_height)
            .map(|(i, entry)| {
                let indent = "  ".repeat(entry.depth);
                let icon = match entry.kind {
                    NodeKind::Dir if entry.expanded => "▼ ",
                    NodeKind::Dir => "▶ ",
                    NodeKind::File => "  ",
                };

                let name_style = match entry.kind {
                    NodeKind::Dir => Style::default().fg(T::BLUE).add_modifier(Modifier::BOLD),
                    NodeKind::File => Style::default().fg(T::TEXT),
                };

                // Git status badge from RepoSnapshot
                let badge = snapshot.and_then(|snap| {
                    if entry.kind == NodeKind::Dir {
                        if snap.dir_has_changes(&entry.ws_path) {
                            Some("●")
                        } else {
                            None
                        }
                    } else {
                        snap.status_for(&entry.ws_path).map(|s| s.label())
                    }
                });

                let mut spans = vec![
                    Span::raw(indent),
                    Span::styled(icon.to_string(), Style::default().fg(T::SUBTEXT)),
                    Span::styled(entry.name.clone(), name_style),
                ];

                if let Some(badge_text) = badge {
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(
                        badge_text.to_string(),
                        Style::default().fg(T::GREEN),
                    ));
                }

                let line = Line::from(spans);
                let item = ListItem::new(line);
                if i == selected {
                    item.style(Style::default().bg(T::OVERLAY))
                } else {
                    item
                }
            })
            .collect();

        let visible_count = viewport_height.min(tree.flat.len().saturating_sub(scroll));
        let hits: Vec<(Rect, usize)> = (0..visible_count)
            .map(|row_idx| {
                let flat_idx = scroll + row_idx;
                let row_rect = Rect::new(inner.x, inner.y + row_idx as u16, inner.width, 1);
                (row_rect, flat_idx)
            })
            .collect();

        (items, hits)
    };

    // Register row-level hit targets (on top of pane)
    for (rect, flat_idx) in hit_entries {
        app.hit_map_mut().push(rect, HitTarget::TreeEntry(flat_idx));
    }

    let list = List::new(items);
    frame.render_widget(list, inner);
}

fn draw_git_placeholder(frame: &mut Frame, app: &mut App, area: Rect) {
    let focus_style = if matches!(app.focus(), Focus::Sidebar) {
        Style::default().fg(T::BLUE)
    } else {
        Style::default().fg(T::SUBTEXT)
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(focus_style)
        .title(" Git ");

    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height < 1 {
        return;
    }

    // Git entries list
    let list_start_y = inner.y;
    let list_height = inner.height as usize;
    app.git_list_height = list_height;

    let entries = app.git_entries();
    let rows = build_git_rows(&entries, &mut app.git_panel);

    // Clamp viewport after building rows
    app.git_panel.clamp_viewport(list_height);
    let scroll = app.git_panel.scroll_offset;

    // Build visible items from unified row space
    let visible: Vec<_> = rows.iter().skip(scroll).take(list_height).collect();
    let mut items: Vec<ListItem> = Vec::new();
    let mut hit_data: Vec<(u16, usize)> = Vec::new(); // (row_offset, entry_idx)

    for (row_offset, row) in visible.iter().enumerate() {
        match row {
            GitRow::Header(text) => {
                items.push(ListItem::new(Line::from(Span::styled(
                    text.clone(),
                    Style::default().fg(T::SUBTEXT).add_modifier(Modifier::BOLD),
                ))));
            }
            GitRow::Entry(idx) => {
                let entry = &entries[*idx];
                let filename = entry.path.rsplit('/').next().unwrap_or(&entry.path);
                let dir = if entry.path.contains('/') {
                    &entry.path[..entry.path.len() - filename.len()]
                } else {
                    ""
                };
                let status_color = if entry.is_staged {
                    T::GREEN
                } else {
                    match entry.status.label() {
                        "M" => T::YELLOW,
                        "U" => T::GREEN,
                        "D" => T::RED,
                        _ => T::TEXT,
                    }
                };
                let line = Line::from(vec![
                    Span::styled(
                        format!(" {} ", entry.status.label()),
                        Style::default().fg(status_color),
                    ),
                    Span::raw(filename.to_string()),
                    Span::styled(format!(" {}", dir), Style::default().fg(T::SUBTEXT)),
                ]);
                let item = if *idx == app.git_panel.selected {
                    ListItem::new(line).style(Style::default().bg(T::OVERLAY))
                } else {
                    ListItem::new(line)
                };
                items.push(item);
                hit_data.push((row_offset as u16, *idx));
            }
        }
    }

    // Register hit targets
    for (row_offset, entry_idx) in &hit_data {
        let row_rect = Rect::new(inner.x, list_start_y + row_offset, inner.width, 1);
        app.hit_map_mut()
            .push(row_rect, HitTarget::GitEntry(*entry_idx));
    }

    let list_area = Rect::new(inner.x, list_start_y, inner.width, list_height as u16);
    let list = List::new(items);
    frame.render_widget(list, list_area);
}

fn draw_preview(frame: &mut Frame, app: &mut App, area: Rect) {
    let focus_style = if matches!(app.focus(), Focus::Preview) {
        Style::default().fg(T::BLUE)
    } else {
        Style::default().fg(T::SUBTEXT)
    };

    let title = match app.selection().ws_path() {
        Some(p) => format!(" {} ", p),
        None => " Preview ".to_string(),
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(focus_style)
        .title(title);

    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Store actual viewport height and clamp preview scroll for resize safety
    let pv_height = inner.height as usize;
    app.preview_viewport_height = pv_height;
    app.preview_mut().clamp_scroll(pv_height);

    // Branch on selection, not on lines content — empty file is a valid loaded state
    if app.selection().ws_path().is_none() {
        let msg = Paragraph::new("No file selected").style(Style::default().fg(T::SUBTEXT));
        frame.render_widget(msg, inner);
        return;
    }

    let viewport_height = inner.height as usize;

    // Determine mode with minimal borrow scope
    let is_diff = app.preview().is_diff();
    let is_image = app.preview().is_image();

    if is_diff {
        // Side-by-side diff rendering
        let half_width = inner.width / 2;

        // Draw vertical separator
        for y in inner.y..inner.y + inner.height {
            let sep = Paragraph::new("│").style(Style::default().fg(T::SUBTEXT));
            frame.render_widget(
                sep,
                Rect::new(inner.x + half_width.saturating_sub(1), y, 1, 1),
            );
        }

        let left_content_width = half_width.saturating_sub(1);
        let left_rect = Rect::new(inner.x, inner.y, left_content_width, inner.height);
        let right_rect = Rect::new(
            inner.x + half_width,
            inner.y,
            inner.width - half_width,
            inner.height,
        );

        let preview = app.preview();
        let left_lines: Vec<Line> = preview
            .diff_rows
            .iter()
            .enumerate()
            .skip(preview.scroll)
            .take(viewport_height)
            .map(|(i, row)| {
                let line_num = format!("{:>3} ", i + 1);
                let mut spans = vec![Span::styled(line_num, Style::default().fg(T::SUBTEXT))];
                spans.extend(row.left.spans.iter().cloned());
                Line::from(spans)
            })
            .collect();

        let right_lines: Vec<Line> = preview
            .diff_rows
            .iter()
            .enumerate()
            .skip(preview.scroll)
            .take(viewport_height)
            .map(|(i, row)| {
                let line_num = format!("{:>3} ", i + 1);
                let mut spans = vec![Span::styled(line_num, Style::default().fg(T::SUBTEXT))];
                spans.extend(row.right.spans.iter().cloned());
                Line::from(spans)
            })
            .collect();

        frame.render_widget(Paragraph::new(left_lines), left_rect);
        frame.render_widget(Paragraph::new(right_lines), right_rect);
    } else if is_image {
        let image_widget = ratatui_image::StatefulImage::default();
        if let Some(ref mut protocol) = app.preview_mut().image_state {
            frame.render_stateful_widget(image_widget, inner, protocol);
        }
    } else {
        // Normal file content with pre-computed syntax highlighting
        let preview = app.preview();
        let lines: Vec<Line> = preview
            .lines
            .iter()
            .enumerate()
            .skip(preview.scroll)
            .take(viewport_height)
            .map(|(i, line)| {
                let line_num = format!("{:>4} ", i + 1);
                let mut spans = vec![Span::styled(line_num, Style::default().fg(T::SUBTEXT))];
                spans.extend(line.spans.iter().cloned());
                Line::from(spans)
            })
            .collect();

        let paragraph = Paragraph::new(lines);
        frame.render_widget(paragraph, inner);
    }
}

fn draw_statusbar(frame: &mut Frame, app: &App, area: Rect) {
    let branch = match &app.snapshot {
        Some(snap) => snap.branch.as_str(),
        None => "no git",
    };

    let file_info = match app.selection().ws_path() {
        Some(p) => p.to_string(),
        None => String::new(),
    };

    let changes_count = app
        .snapshot
        .as_ref()
        .map(|s| {
            let staged = s.staged.len();
            let unstaged = s.unstaged.len();
            if staged + unstaged > 0 {
                format!(" +{} ~{}", staged, unstaged)
            } else {
                String::new()
            }
        })
        .unwrap_or_default();

    let left = Line::from(vec![
        Span::styled("  ", Style::default().bg(T::SURFACE)),
        Span::styled(
            format!(" {} ", branch),
            Style::default().fg(T::BLUE).bg(T::SURFACE),
        ),
        Span::styled(changes_count, Style::default().fg(T::YELLOW).bg(T::SURFACE)),
        Span::styled(" | ", Style::default().fg(T::SUBTEXT).bg(T::SURFACE)),
        Span::styled(file_info, Style::default().fg(T::TEXT).bg(T::SURFACE)),
    ]);

    let paragraph = Paragraph::new(left).style(Style::default().bg(T::SURFACE));
    frame.render_widget(paragraph, area);
}
