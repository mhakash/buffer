//! Open dialogs that offer only some file types. GPUI's `prompt_for_paths` can't filter by type,
//! so on macOS this opens the `NSOpenPanel` itself with `allowedContentTypes` (other files are
//! greyed out); elsewhere it uses GPUI's dialog and drops the files of other types afterwards.

use std::path::PathBuf;

use futures::channel::oneshot;
use gpui_kit::{App, SharedString};

/// What to offer: files with one of `extensions` (no dot, any case), and folders if `folders`.
pub struct Pick {
    pub extensions: &'static [&'static str],
    pub folders: bool,
    pub multiple: bool,
    pub prompt: SharedString,
}

impl Pick {
    fn keeps(&self, path: &std::path::Path) -> bool {
        if path.is_dir() {
            return self.folders;
        }
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| self.extensions.iter().any(|x| x.eq_ignore_ascii_case(e)))
    }
}

/// Asks for paths; `None` when cancelled.
pub async fn paths(pick: Pick, cx: &mut gpui_kit::AsyncApp) -> Option<Vec<PathBuf>> {
    let rx = cx.update(|cx| start(&pick, cx));
    let paths = rx.await.ok().flatten()?;
    Some(paths.into_iter().filter(|p| pick.keeps(p)).collect())
}

#[cfg(target_os = "macos")]
fn start(pick: &Pick, _cx: &mut App) -> oneshot::Receiver<Option<Vec<PathBuf>>> {
    mac::open_panel(pick)
}

#[cfg(not(target_os = "macos"))]
fn start(pick: &Pick, cx: &mut App) -> oneshot::Receiver<Option<Vec<PathBuf>>> {
    let (tx, rx) = oneshot::channel();
    let paths = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
        files: true,
        directories: pick.folders,
        multiple: pick.multiple,
        prompt: Some(pick.prompt.clone()),
    });
    cx.background_executor()
        .spawn(async move {
            let _ = tx.send(paths.await.ok().and_then(|r| r.ok()).flatten());
        })
        .detach();
    rx
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::Cell;
    use std::path::PathBuf;

    use block2::RcBlock;
    use futures::channel::oneshot;
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, class, msg_send};
    use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSArray, NSString};
    use objc2_uniform_type_identifiers::UTType;

    use super::Pick;

    pub fn open_panel(pick: &Pick) -> oneshot::Receiver<Option<Vec<PathBuf>>> {
        let (tx, rx) = oneshot::channel();
        // Called from app code, on the main thread; AppKit panels need it.
        if MainThreadMarker::new().is_none() {
            return rx;
        }
        // As GPUI does: AppKit can return nil here despite the binding's non-null type.
        let panel: Option<Retained<NSOpenPanel>> =
            unsafe { msg_send![class!(NSOpenPanel), openPanel] };
        let Some(panel) = panel else {
            return rx;
        };
        let types: Vec<Retained<UTType>> = pick
            .extensions
            .iter()
            .filter_map(|e| UTType::typeWithFilenameExtension(&NSString::from_str(e)))
            .collect();
        panel.setCanChooseFiles(true);
        panel.setCanChooseDirectories(pick.folders);
        panel.setAllowsMultipleSelection(pick.multiple);
        panel.setCanCreateDirectories(true);
        panel.setResolvesAliases(true);
        panel.setAllowedContentTypes(&NSArray::from_retained_slice(&types));
        panel.setPrompt(Some(&NSString::from_str(&pick.prompt)));
        let tx = Cell::new(Some(tx));
        let handler = RcBlock::new({
            let panel = panel.clone();
            move |response: NSModalResponse| {
                let Some(tx) = tx.take() else {
                    return;
                };
                let paths = (response == NSModalResponseOK).then(|| {
                    panel
                        .URLs()
                        .iter()
                        .filter(|url| url.isFileURL())
                        .filter_map(|url| url.to_file_path())
                        .collect()
                });
                let _ = tx.send(paths);
            }
        });
        panel.beginWithCompletionHandler(&handler);
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_types_asked_for() {
        let dir = std::env::temp_dir();
        let pick = Pick {
            extensions: &["excalidraw"],
            folders: false,
            multiple: true,
            prompt: "Add".into(),
        };
        assert!(pick.keeps(&dir.join("a.Excalidraw")));
        assert!(!pick.keeps(&dir.join("a.png")));
        assert!(!pick.keeps(&dir.join("excalidraw")));
        assert!(!pick.keeps(&dir));
        assert!(
            Pick {
                folders: true,
                ..pick
            }
            .keeps(&dir)
        );
    }
}
