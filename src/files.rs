use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use ignore::WalkBuilder;

use crate::model::file_tree::{FileNode, FileTree, NodeKind};

/// Build a FileTree from a directory, respecting .gitignore.
pub fn build_file_tree(root: &Path) -> anyhow::Result<FileTree> {
    let root_node = build_node(root, "", true)?;
    Ok(FileTree::new(root_node))
}

fn build_node(path: &Path, ws_rel: &str, is_root: bool) -> anyhow::Result<FileNode> {
    let name = if is_root {
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string())
    } else {
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    };

    if path.is_dir() {
        // Use ignore crate WalkBuilder for .gitignore filtering, depth 1 for immediate children
        let mut dirs: BTreeMap<String, FileNode> = BTreeMap::new();
        let mut files: BTreeMap<String, FileNode> = BTreeMap::new();

        let walker = WalkBuilder::new(path)
            .max_depth(Some(1))
            .hidden(false) // show dotfiles — filtering is only via .gitignore
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .sort_by_file_name(|a, b| a.cmp(b))
            .build();

        for entry in walker {
            let entry = entry?;
            let entry_path = entry.path();

            // Skip the directory itself
            if entry_path == path {
                continue;
            }

            let child_name = entry_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();

            // Skip .git directory
            if child_name == ".git" {
                continue;
            }

            let child_ws = if ws_rel.is_empty() {
                child_name.clone()
            } else {
                format!("{}/{}", ws_rel, child_name)
            };

            if entry_path.is_dir() {
                // Recursively build subtree (collapsed by default)
                let child_node = build_node(entry_path, &child_ws, false)?;
                dirs.insert(child_name, child_node);
            } else {
                files.insert(
                    child_name.clone(),
                    FileNode {
                        name: child_name,
                        path: entry_path.to_path_buf(),
                        ws_path: child_ws,
                        kind: NodeKind::File,
                        children: vec![],
                        expanded: false,
                    },
                );
            }
        }

        // Directories first, then files (both sorted alphabetically via BTreeMap)
        let mut children: Vec<FileNode> = dirs.into_values().collect();
        children.extend(files.into_values());

        Ok(FileNode {
            name,
            path: path.to_path_buf(),
            ws_path: ws_rel.to_string(),
            kind: NodeKind::Dir,
            children,
            expanded: is_root, // root is expanded by default
        })
    } else {
        Ok(FileNode {
            name,
            path: path.to_path_buf(),
            ws_path: ws_rel.to_string(),
            kind: NodeKind::File,
            children: vec![],
            expanded: false,
        })
    }
}

/// Check if a file is an image based on its extension.
pub fn is_image(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" | "tiff" | "tif"
    )
}

/// Read file content as string.
/// Caps at 1MB to avoid loading huge files into memory.
/// Returns error for binary/unreadable files.
pub fn read_file(path: &Path) -> anyhow::Result<String> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > 1_048_576 {
        anyhow::bail!(
            "File too large ({:.1} MB). Open with $EDITOR instead.",
            metadata.len() as f64 / 1_048_576.0
        );
    }
    let content = fs::read_to_string(path)?;
    Ok(content)
}
