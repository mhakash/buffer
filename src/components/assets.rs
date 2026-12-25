use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString, assets::icon_assets};

// gpui-kit embeds only its component icons; list any other Lucide icon the app uses here.
icon_assets!(
    ExtraIcons,
    [
        ArrowLeft,
        AtSign,
        BetweenHorizontalEnd,
        BetweenHorizontalStart,
        BetweenVerticalEnd,
        BetweenVerticalStart,
        Brain,
        Braces,
        Calendar,
        ChevronsUpDown,
        Circle,
        ClipboardPaste,
        CircleCheck,
        CircleDot,
        Clock,
        Coffee,
        CopyPlus,
        Crosshair,
        Download,
        Eraser,
        Eye,
        File,
        FileImage,
        FilePlus,
        FileText,
        Flag,
        Flame,
        FlaskConical,
        FolderOpen,
        FolderPlus,
        Folders,
        GitPullRequest,
        GripVertical,
        Hash,
        Heading1,
        Heading2,
        Heading3,
        Hourglass,
        Keyboard,
        KeyRound,
        LayoutGrid,
        Link,
        Lock,
        List,
        ListChecks,
        ListOrdered,
        ListTodo,
        Maximize2,
        Minimize2,
        Minus,
        MonitorUp,
        Moon,
        NotebookPen,
        NotepadText,
        Palette,
        PanelRightOpen,
        Paperclip,
        Pause,
        Pencil,
        Play,
        Plus,
        Presentation,
        Quote,
        RotateCcw,
        Scissors,
        ScrollText,
        SkipForward,
        SlidersHorizontal,
        Scan,
        Search,
        Shapes,
        SunMoon,
        SquareCode,
        SquarePen,
        StickyNote,
        Table,
        Sun,
        Tags,
        Target,
        Ticket,
        Timer,
        Trash,
        Trophy,
        Type,
        Unlink,
        Upload,
        Workflow,
        X,
        Zap,
    ]
);

/// gpui-kit's component icons plus `ExtraIcons`; register with `Application::with_assets`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        if let Ok(Some(bytes)) = gpui_kit::assets::Assets.load(path) {
            return Ok(Some(bytes));
        }
        // Full Lucide catalog (~750 KB): lets block types pick any icon by name.
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::assets::IconName;

    use super::*;

    #[test]
    fn every_used_icon_has_an_asset() {
        for name in [
            IconName::ArrowLeft,
            IconName::AtSign,
            IconName::Hash,
            IconName::ArrowUp,
            IconName::ArrowDown,
            IconName::Copy,
            IconName::CopyPlus,
            IconName::Download,
            IconName::File,
            IconName::FileImage,
            IconName::FilePlus,
            IconName::FileText,
            IconName::Paperclip,
            IconName::Upload,
            IconName::GripVertical,
            IconName::Heading1,
            IconName::Heading2,
            IconName::Heading3,
            IconName::List,
            IconName::ListOrdered,
            IconName::ListTodo,
            IconName::Minus,
            IconName::Quote,
            IconName::SquareCode,
            IconName::Type,
            IconName::Workflow,
            IconName::BookOpen,
            IconName::Calendar,
            IconName::Clock,
            IconName::Eye,
            IconName::FolderOpen,
            IconName::FolderPlus,
            IconName::ChevronsUpDown,
            IconName::Maximize2,
            IconName::PanelRightOpen,
            IconName::SquarePen,
            IconName::Tags,
            IconName::Brain,
            IconName::Check,
            IconName::Circle,
            IconName::CircleCheck,
            IconName::CircleDot,
            IconName::Hourglass,
            IconName::ExternalLink,
            IconName::GitPullRequest,
            IconName::Globe,
            IconName::Link,
            IconName::ListChecks,
            IconName::NotebookPen,
            IconName::ScrollText,
            IconName::Ticket,
            IconName::Coffee,
            IconName::Flag,
            IconName::Flame,
            IconName::FlaskConical,
            IconName::NotepadText,
            IconName::GripVertical,
            IconName::ListTodo,
            IconName::Moon,
            IconName::Pause,
            IconName::Pencil,
            IconName::Play,
            IconName::Presentation,
            IconName::LayoutGrid,
            IconName::Palette,
            IconName::Minimize2,
            IconName::ChevronLeft,
            IconName::Crosshair,
            IconName::Eraser,
            IconName::Keyboard,
            IconName::MonitorUp,
            IconName::Plus,
            IconName::Quote,
            IconName::RotateCcw,
            IconName::Settings,
            IconName::SkipForward,
            IconName::Shapes,
            IconName::Scan,
            IconName::Search,
            IconName::SunMoon,
            IconName::Plus,
            IconName::Sun,
            IconName::Target,
            IconName::Timer,
            IconName::StickyNote,
            IconName::Trash,
            IconName::Search,
            IconName::FileText,
            IconName::Trophy,
            IconName::X,
            IconName::Zap,
            IconName::Braces,
            IconName::Lock,
            IconName::RefreshCw,
            IconName::ChevronDown,
            IconName::ChevronRight,
            IconName::Table,
            IconName::BetweenHorizontalStart,
            IconName::BetweenHorizontalEnd,
            IconName::BetweenVerticalStart,
            IconName::BetweenVerticalEnd,
            IconName::ClipboardPaste,
            IconName::Scissors,
            IconName::Unlink,
        ] {
            let bytes = Assets.load(&name.path()).unwrap().unwrap();
            assert!(std::str::from_utf8(&bytes).unwrap().contains("<svg"));
        }
        // Block type icons come from the full catalog by name.
        assert!(Assets.load("icons/kanban.svg").unwrap().is_some());
    }
}
