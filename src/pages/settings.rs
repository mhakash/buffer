//! Settings, shown by `Workspace` as a modal: section nav on the left, the section on the right.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, Theme,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    switch::Switch,
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, Focusable, FontWeight, ScrollHandle, SharedString,
    Subscription, Window, div, point, prelude::*, px, rgb,
};

use crate::{
    components::{Look, confirm::confirm_delete, fx, icon_button, look_preview},
    prefs,
    slides::{self, theme::SlideTheme},
    storage,
    tasks::TaskStore,
    theme::{self, Appearance},
    vault::{self, Scope},
    workspaces,
};

const APPEARANCES: [Appearance; 2] = [Appearance::Light, Appearance::Dark];
const TIME_FORMATS: [crate::prefs::TimeFormat; 2] =
    [crate::prefs::TimeFormat::H24, crate::prefs::TimeFormat::H12];
const NAV_W: f32 = 220.;
/// Width of the label column in a Secrets & config row.
const VAULT_NAME_W: f32 = 180.;

/// One entry of the settings nav.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Preferences,
    Prompts,
    Workspaces,
    Secrets,
    General,
    Categories,
}

impl Section {
    /// App-wide sections, under "Buffer" in the nav.
    const APP: [Section; 4] = [
        Section::Preferences,
        Section::Prompts,
        Section::Workspaces,
        Section::Secrets,
    ];
    /// Sections of the active workspace, under its name.
    const WORKSPACE: [Section; 2] = [Section::General, Section::Categories];

    /// Its name in a link (`buffer://settings/<key>`).
    pub fn key(self) -> &'static str {
        match self {
            Section::Preferences => "preferences",
            Section::Prompts => "prompts",
            Section::Workspaces => "workspaces",
            Section::Secrets => "secrets",
            Section::General => "general",
            Section::Categories => "categories",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::APP
            .into_iter()
            .chain(Self::WORKSPACE)
            .find(|s| s.key().eq_ignore_ascii_case(key))
    }

    fn label(self) -> &'static str {
        match self {
            Section::Preferences => "Preferences",
            Section::Prompts => "Prompts",
            Section::Workspaces => "Workspaces",
            Section::Secrets => "Secrets & config",
            Section::General => "General",
            Section::Categories => "Categories",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Section::Preferences => IconName::SlidersHorizontal,
            Section::Prompts => IconName::Brain,
            Section::Workspaces => IconName::Folders,
            Section::Secrets => IconName::KeyRound,
            Section::General => IconName::Settings,
            Section::Categories => IconName::Tags,
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Section::Preferences => "Choose how Buffer looks and moves",
            Section::Prompts => {
                "What Buffer gives an AI (Claude, ChatGPT, Cursor…) so it writes for this app"
            }
            Section::Workspaces => {
                "Each workspace keeps its tasks, notes and focus history in its own folder"
            }
            Section::Secrets => {
                "Values for block scripts. In a block's Environment use secret:NAME or \
                 config:NAME; from a script run buffer-get NAME. Stored in vault.json in the app \
                 folder (only you can read it); secret values are never shown here."
            }
            Section::General => "Settings for this workspace only",
            Section::Categories => {
                "Click a color dot to change it. Deleting a category keeps its tasks."
            }
        }
    }
}

/// The close button was pressed; `Workspace` hides the modal.
pub struct CloseSettings;

pub struct SettingsPage {
    store: Entity<TaskStore>,
    section: Section,
    scroll: ScrollHandle,
    category_input: Entity<InputState>,
    /// Renames the active workspace as you type.
    workspace_name: Entity<InputState>,
    new_workspace: Entity<InputState>,
    new_workspace_error: Option<SharedString>,
    /// Secrets & config: showing this workspace's overrides (else all-workspace values).
    vault_workspace: bool,
    vault_name: Entity<InputState>,
    vault_value: Entity<InputState>,
    vault_secret: bool,
    vault_error: Option<SharedString>,
    /// Prompts: the user's own instructions for the slides prompt; the built-in prompt shown.
    slides_prompt: Entity<TextareaState>,
    show_slides_prompt: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CloseSettings> for SettingsPage {}

impl SettingsPage {
    pub fn new(store: Entity<TaskStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let category_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("New category name, then Enter"));
        let active = workspaces::get(cx).active().name.clone();
        let workspace_name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Workspace name")
                .default_value(active)
        });
        let new_workspace =
            cx.new(|cx| InputState::new(window, cx).placeholder("New workspace name, then Enter"));
        let vault_name = cx.new(|cx| InputState::new(window, cx).placeholder("NAME"));
        let vault_value = cx.new(|cx| InputState::new(window, cx).placeholder("Value"));
        let slides_prompt = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .auto_grow(4, 20)
                .placeholder("e.g. Use the night theme. Notes on every slide.");
            state.set_value(prefs::get(cx).slides_prompt.clone(), window, cx);
            state
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &slides_prompt,
                window,
                |_, input, event: &InputEvent, _, cx| {
                    if let InputEvent::Change = event {
                        let text = input.read(cx).value().to_string();
                        if prefs::get(cx).slides_prompt != text {
                            prefs::update(cx, |p| p.slides_prompt = text);
                        }
                    }
                },
            ),
            cx.subscribe_in(
                &workspace_name,
                window,
                |_, input, event: &InputEvent, _, cx| {
                    if let InputEvent::Change = event {
                        let name = input.read(cx).value().to_string();
                        let id = workspaces::get(cx).active().id;
                        workspaces::rename(id, &name, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &new_workspace,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        let name = input.read(cx).value().trim().to_string();
                        if name.is_empty() {
                            return;
                        }
                        // Success rebuilds this page for the new workspace.
                        if let Err(err) = workspaces::create(&name, cx) {
                            this.new_workspace_error =
                                Some(format!("Couldn't create workspace: {err:#}").into());
                            cx.notify();
                        }
                    }
                },
            ),
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &vault_value,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.save_vault_item(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &category_input,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        let name = input.read(cx).value().to_string();
                        this.store
                            .update(cx, |store, cx| store.ensure_category(&name, cx));
                        input.update(cx, |input, cx| input.set_value("", window, cx));
                    }
                },
            ),
        ];
        Self {
            store,
            section: Section::Preferences,
            scroll: ScrollHandle::new(),
            category_input,
            workspace_name,
            new_workspace,
            new_workspace_error: None,
            vault_workspace: false,
            vault_name,
            vault_value,
            vault_secret: false,
            vault_error: None,
            slides_prompt,
            show_slides_prompt: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn section(&self) -> Section {
        self.section
    }

    pub fn show(&mut self, section: Section, cx: &mut Context<Self>) {
        if self.section != section {
            self.section = section;
            self.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    }

    pub fn focus_new_workspace(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_workspace.focus_handle(cx).focus(window, cx);
    }

    fn render_nav(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let workspace = workspaces::get(cx).active().name.clone();
        let group = |label: SharedString| {
            div()
                .px_2()
                .pt_3()
                .pb_1()
                .text_xs()
                .truncate()
                .text_color(theme.muted_foreground)
                .child(label)
        };
        let item = |ix: usize, section: Section, cx: &Context<Self>| {
            let active = section == self.section;
            h_flex()
                .id(("settings-nav", ix))
                .h(px(28.))
                .flex_none()
                .gap_2()
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .text_sm()
                .when(active, |this| {
                    this.bg(theme.secondary_active)
                        .text_color(theme.foreground)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!active, |this| {
                    this.text_color(theme.sidebar_foreground)
                        .hover(|s| s.bg(theme.secondary))
                })
                .child(
                    Icon::new(section.icon())
                        .small()
                        .flex_none()
                        .text_color(if active {
                            theme.foreground
                        } else {
                            theme.muted_foreground
                        }),
                )
                .child(div().flex_1().min_w_0().truncate().child(section.label()))
                .on_click(cx.listener(move |this, _, _, cx| this.show(section, cx)))
        };
        v_flex()
            .w(px(NAV_W))
            .flex_none()
            .h_full()
            .p_2()
            .gap_0p5()
            .bg(theme.sidebar)
            // The modal's `overflow_hidden` clips to a rectangle, not its rounded corners: round
            // the fill to match (modal radius minus its 1px border).
            .rounded_l(px(11.))
            .border_r_1()
            .border_color(theme.border)
            .child(group("Buffer".into()))
            .children(
                Section::APP
                    .iter()
                    .enumerate()
                    .map(|(ix, s)| item(ix, *s, cx)),
            )
            .child(group(workspace.into()))
            .children(
                Section::WORKSPACE
                    .iter()
                    .enumerate()
                    .map(|(ix, s)| item(Section::APP.len() + ix, *s, cx)),
            )
            .child(div().flex_1())
            .child(
                div()
                    .px_2()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(concat!("Buffer v", env!("CARGO_PKG_VERSION"))),
            )
    }

    fn render_preferences(&self, theme: &Theme, cx: &App) -> Div {
        let current = Appearance::current(cx);
        v_flex()
            .child(heading("Appearance", theme))
            .child(row(
                "Theme",
                Some("Light or dark, for every workspace"),
                TabBar::new("appearance")
                    .segmented()
                    .small()
                    .selected_index(APPEARANCES.iter().position(|a| *a == current).unwrap_or(0))
                    .children(APPEARANCES.map(|a| Tab::new().label(a.label())))
                    .on_click(|ix, _, cx| theme::set(APPEARANCES[*ix], cx)),
                theme,
            ))
            .child(row(
                "Time format",
                Some("How times appear in clocks, logs and timestamps"),
                TabBar::new("time-format")
                    .segmented()
                    .small()
                    .selected_index(
                        TIME_FORMATS
                            .iter()
                            .position(|f| *f == prefs::get(cx).time_format)
                            .unwrap_or(0),
                    )
                    .children(TIME_FORMATS.map(|f| Tab::new().label(f.label())))
                    .on_click(|ix, _, cx| {
                        let fmt = TIME_FORMATS[*ix];
                        prefs::update(cx, |p| p.time_format = fmt);
                    }),
                theme,
            ))
            .child(row(
                "Live indicators",
                Some("Pulse the running timer and blocks while they run"),
                Switch::new("ambient")
                    .checked(prefs::get(cx).ambient)
                    .on_click(|checked: &bool, _, cx| {
                        let checked = *checked;
                        prefs::update(cx, |p| p.ambient = checked);
                    }),
                theme,
            ))
            .child(heading("Diagrams", theme))
            .child(
                div()
                    .pb_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        "How Mermaid diagrams look by default. A diagram can pick its own \
                         theme from its hover menu.",
                    ),
            )
            .child(self.render_diagram_themes(theme, cx))
            .child(heading("Slides", theme))
            .child(
                div()
                    .pb_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        "How notes look when presented (⌘⌥P). A note can pick its own with a \
                         theme property.",
                    ),
            )
            .child(self.render_slide_themes(theme, cx))
    }

    /// The default slide theme: a preview card per theme, the default ringed.
    fn render_slide_themes(&self, theme: &Theme, cx: &App) -> Div {
        let current = SlideTheme::default(cx);
        div()
            .grid()
            .grid_cols(3)
            .gap_3()
            .children(slides::theme::ALL.into_iter().map(|look| {
                let selected = look == current;
                v_flex()
                    .id(SharedString::from(format!("slide-theme-{}", look.id)))
                    .rounded_lg()
                    .overflow_hidden()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if selected { theme.ring } else { theme.border })
                    .hover(|card| card.border_color(theme.ring))
                    .child(slides::theme::preview(look, cx))
                    .child(
                        h_flex()
                            .px_2()
                            .py_1p5()
                            .gap_1()
                            .border_t_1()
                            .border_color(theme.border)
                            .text_xs()
                            .when(selected, |label| label.font_weight(FontWeight::MEDIUM))
                            .child(div().flex_1().truncate().child(look.name))
                            .when(selected, |label| {
                                label.child(
                                    Icon::new(IconName::Check)
                                        .xsmall()
                                        .text_color(theme.foreground),
                                )
                            }),
                    )
                    .on_click(move |_, _, cx| {
                        let id = (look != slides::theme::APP).then(|| look.id.to_string());
                        prefs::update(cx, |p| p.slide_theme = id);
                    })
            }))
    }

    /// The diagram theme picker: a preview card per theme, the default ringed.
    fn render_diagram_themes(&self, theme: &Theme, cx: &App) -> Div {
        let current = Look::default(cx);
        div()
            .grid()
            .grid_cols(3)
            .gap_3()
            .children(Look::all().enumerate().map(|(ix, look)| {
                let selected = look == current;
                v_flex()
                    .id(("diagram-theme", ix))
                    .rounded_lg()
                    .overflow_hidden()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if selected { theme.ring } else { theme.border })
                    .when(selected, |card| card.shadow_sm())
                    .hover(|card| card.border_color(theme.ring))
                    .child(look_preview(look, cx))
                    .child(
                        h_flex()
                            .px_2()
                            .py_1p5()
                            .gap_1()
                            .border_t_1()
                            .border_color(theme.border)
                            .text_xs()
                            .when(selected, |label| label.font_weight(FontWeight::MEDIUM))
                            .child(div().flex_1().truncate().child(look.name()))
                            .when(selected, |label| {
                                label.child(
                                    Icon::new(IconName::Check)
                                        .xsmall()
                                        .text_color(theme.foreground),
                                )
                            }),
                    )
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(look.description())
                            .build(window, cx)
                    })
                    .on_click(move |_, _, cx| {
                        let id = (look != Look::App).then(|| look.id().to_string());
                        prefs::update(cx, |p| p.diagram_theme = id);
                    })
            }))
    }

    fn render_workspaces(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let registry = workspaces::get(cx);
        let active = registry.active().id;
        let entries = registry.entries().to_vec();

        let rows = entries.into_iter().map(|entry| {
            let id = entry.id;
            let is_active = id == active;
            let root = entry.root();
            let group = SharedString::from(format!("workspace-row-{id}"));
            let reveal = {
                let root = root.clone();
                icon_button(
                    ("workspace-reveal", id),
                    IconName::FolderOpen,
                    theme.muted_foreground,
                    crate::actions::SHOW_IN_FOLDER,
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.reveal_path(&root);
                })
            };
            let remove = (!is_active && !entry.is_default()).then(|| {
                let (name, root) = (entry.name.clone(), root.clone());
                icon_button(
                    ("workspace-remove", id),
                    IconName::X,
                    theme.danger,
                    "Remove from list",
                )
                .on_click(cx.listener(move |_, _, window, cx| {
                    cx.stop_propagation();
                    confirm_delete(
                        window,
                        cx,
                        "Remove workspace?",
                        format!(
                            "“{name}” leaves this list. Its files stay in {}.",
                            root.display()
                        ),
                        move |_, cx| workspaces::remove(id, cx),
                    );
                }))
            });
            h_flex()
                .id(("workspace-row", id))
                .group(group.clone())
                .gap_3()
                .px_2()
                .py_1p5()
                .rounded_lg()
                .when(is_active, |this| this.bg(theme.secondary_active))
                .when(!is_active, |this| {
                    this.cursor_pointer()
                        .hover(|s| s.bg(theme.secondary))
                        .on_click(move |_, _, cx| workspaces::switch(id, cx))
                })
                .child(
                    Icon::new(if is_active {
                        IconName::Check
                    } else {
                        IconName::FolderOpen
                    })
                    .xsmall()
                    .flex_none()
                    .text_color(if is_active {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .when(is_active, |d| d.font_weight(FontWeight::MEDIUM))
                                .child(entry.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(theme.muted_foreground)
                                .child(tilde(&root)),
                        ),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .opacity(0.)
                        .group_hover(group, |s| s.opacity(1.))
                        .child(reveal)
                        .children(remove),
                )
        });

        v_flex()
            .child(heading("Your workspaces", theme))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .pb_2()
                    .child("Click one to switch to it."),
            )
            .child(v_flex().gap_0p5().children(rows))
            .child(heading("Add a workspace", theme))
            .child(
                h_flex()
                    .gap_2()
                    .child(field(&self.new_workspace, theme).flex_1())
                    .child(
                        Button::new("open-workspace-folder")
                            .secondary()
                            .small()
                            .rounded(crate::components::CONTROL)
                            .icon(IconName::FolderPlus)
                            .label("Open folder…")
                            .on_click(|_, _, cx| workspaces::prompt_open_folder(cx)),
                    ),
            )
            .children(
                self.new_workspace_error
                    .clone()
                    .map(|err| div().pt_1().text_xs().text_color(theme.danger).child(err)),
            )
    }

    fn render_prompts(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let shown = self.show_slides_prompt;
        let button = |id: &'static str, label: &'static str| {
            Button::new(id)
                .secondary()
                .small()
                .rounded(crate::components::CONTROL)
                .label(label)
        };
        v_flex()
            .child(heading("Slides", theme))
            .child(row(
                "Built-in prompt",
                Some(
                    "Teaches an AI the slide syntax and how to write a good deck. Copy slides \
                     prompt for AI (a note's ⋯ menu) copies it with your instructions below.",
                ),
                h_flex()
                    .gap_2()
                    .child(
                        button("slides-prompt-show", if shown { "Hide" } else { "Show" }).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.show_slides_prompt = !this.show_slides_prompt;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        button("slides-prompt-copy", "Copy")
                            .on_click(|_, window, cx| slides::copy_prompt(window, cx)),
                    ),
                theme,
            ))
            .when(shown, |this| {
                this.child(
                    div()
                        .id("slides-prompt")
                        .mt_1()
                        .max_h(px(420.))
                        .overflow_y_scroll()
                        .px_4()
                        .py_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.secondary)
                        .text_sm()
                        .child(crate::components::markdown_view(
                            "slides-prompt-text",
                            slides::PROMPT,
                            crate::components::markdown_style(),
                            std::path::PathBuf::new(),
                        )),
                )
            })
            .child(
                v_flex()
                    .gap_0p5()
                    .pt_4()
                    .child(div().text_sm().child("Your instructions"))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(
                        "Added after the built-in prompt every time you copy it: your \
                                 theme, tone, length, audience, company style. They win where \
                                 they differ from the built-in guidance.",
                    ))
                    .child(
                        div()
                            .mt_2()
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                Textarea::new(&self.slides_prompt)
                                    .appearance(false)
                                    .with_size(gpui_kit::component::Size::XSmall)
                                    .text_size(px(13.)),
                            ),
                    ),
            )
    }

    fn render_general(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let data_dir = storage::data_dir();
        v_flex()
            .child(heading("Workspace", theme))
            .child(row(
                "Name",
                Some("Shown in the sidebar's workspace switcher"),
                field(&self.workspace_name, theme).w(px(220.)),
                theme,
            ))
            .child(row(
                "Run block scripts",
                Some(
                    "Custom blocks in this workspace run the scripts in its blocks folder. \
                     Only allow it for folders you trust.",
                ),
                Switch::new("blocks-trusted")
                    .checked(workspaces::blocks_trusted(cx))
                    .on_click(|checked: &bool, _, cx| workspaces::set_blocks_trusted(*checked, cx)),
                theme,
            ))
            .child(heading("Data", theme))
            .child(row(
                "Folder",
                Some(format!("Saves automatically to {}", tilde(&data_dir))),
                Button::new("reveal-data")
                    .secondary()
                    .small()
                    .rounded(crate::components::CONTROL)
                    .label(crate::actions::SHOW_IN_FOLDER)
                    .on_click(move |_, _, cx| {
                        let _ = std::fs::create_dir_all(&data_dir);
                        cx.reveal_path(&data_dir.join("tasks.json"));
                    }),
                theme,
            ))
    }

    fn vault_scope(&self, cx: &App) -> Scope {
        if self.vault_workspace {
            Scope::Workspace(workspaces::get(cx).active().id)
        } else {
            Scope::All
        }
    }

    /// Adds or replaces the item named in the form.
    fn save_vault_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.vault_name.read(cx).value().trim().to_string();
        let value = self.vault_value.read(cx).value().to_string();
        if !vault::valid_name(&name) {
            self.vault_error =
                Some("Name: letters, digits, _ - . (not starting with a digit)".into());
            cx.notify();
            return;
        }
        let scope = self.vault_scope(cx);
        let item = vault::Item {
            name,
            value,
            secret: self.vault_secret,
        };
        vault::update(cx, |v| v.set(scope, item));
        self.vault_error = None;
        self.vault_secret = false;
        self.vault_name
            .update(cx, |i, cx| i.set_value("", window, cx));
        self.vault_value.update(cx, |i, cx| {
            i.set_value("", window, cx);
            i.set_masked(false, window, cx);
        });
        cx.notify();
    }

    /// Loads an item into the form to change it; a secret's value is never put back in a field.
    fn edit_vault_item(&mut self, item: &vault::Item, window: &mut Window, cx: &mut Context<Self>) {
        self.vault_secret = item.secret;
        let (name, value) = (
            item.name.clone(),
            if item.secret {
                String::new()
            } else {
                item.value.clone()
            },
        );
        self.vault_name
            .update(cx, |i, cx| i.set_value(name, window, cx));
        self.vault_value.update(cx, |i, cx| {
            i.set_value(value, window, cx);
            i.set_masked(item.secret, window, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    fn render_vault(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let scope = self.vault_scope(cx);
        let vault = vault::get(cx).clone();
        let workspace = workspaces::get(cx).active().name.clone();
        let items = vault.items(scope).to_vec();

        let rows = items.into_iter().map(|item| {
            let name = item.name.clone();
            let group = SharedString::from(format!("vault-row-{name}"));
            let overrides =
                matches!(scope, Scope::Workspace(_)) && vault.global.iter().any(|g| g.name == name);
            let edit = {
                let item = item.clone();
                icon_button(
                    SharedString::from(format!("vault-edit-{name}")),
                    IconName::Pencil,
                    theme.muted_foreground,
                    if item.secret { "Replace value" } else { "Edit" },
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.edit_vault_item(&item, window, cx)),
                )
            };
            let remove = {
                let name = name.clone();
                icon_button(
                    SharedString::from(format!("vault-remove-{name}")),
                    IconName::X,
                    theme.danger,
                    "Delete",
                )
                .on_click(cx.listener(move |_, _, window, cx| {
                    let name = name.clone();
                    let target = name.clone();
                    confirm_delete(
                        window,
                        cx,
                        format!("Delete “{name}”?"),
                        "Block scripts that use it will fail until it's set again.",
                        move |_, cx| vault::update(cx, |v| v.remove(scope, &target)),
                    );
                }))
            };
            h_flex()
                .id(SharedString::from(format!("vault-row-{name}")))
                .group(group.clone())
                .gap_3()
                .px_2()
                .py_1()
                .rounded_lg()
                .hover(|s| s.bg(theme.secondary))
                .child(
                    Icon::new(if item.secret {
                        IconName::Lock
                    } else {
                        IconName::Braces
                    })
                    .xsmall()
                    .flex_none()
                    .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .w(px(VAULT_NAME_W))
                        .flex_none()
                        .truncate()
                        .text_sm()
                        .font_family(theme.mono_font_family.clone())
                        .child(item.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(if item.secret {
                            "••••••••".to_string()
                        } else {
                            item.value.clone()
                        }),
                )
                .when(overrides, |r| {
                    r.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("overrides"),
                    )
                })
                .child(
                    h_flex()
                        .flex_none()
                        .opacity(0.)
                        .group_hover(group, |s| s.opacity(1.))
                        .child(edit)
                        .child(remove),
                )
        });
        let empty = vault.items(scope).is_empty();
        let secret = self.vault_secret;

        v_flex()
            .child(
                h_flex()
                    .mt_8()
                    .pb_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        TabBar::new("vault-scope")
                            .segmented()
                            .small()
                            .selected_index(self.vault_workspace as usize)
                            .child(Tab::new().label("All workspaces"))
                            .child(Tab::new().label(format!("Only “{workspace}”")))
                            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                this.vault_workspace = *ix == 1;
                                cx.notify();
                            })),
                    ),
            )
            .child(v_flex().pt_2().gap_0p5().children(rows))
            .when(empty, |c| {
                c.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(if self.vault_workspace {
                            "No overrides: this workspace uses the all-workspaces values."
                        } else {
                            "Nothing yet."
                        }),
                )
            })
            .child(heading("Add or change a value", theme))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        field(&self.vault_name, theme)
                            .w(px(VAULT_NAME_W))
                            .flex_none(),
                    )
                    .child(field(&self.vault_value, theme).flex_1().min_w_0())
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_1()
                            .items_center()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(
                                Switch::new("vault-secret")
                                    .small()
                                    .checked(secret)
                                    .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                        this.vault_secret = *checked;
                                        let checked = *checked;
                                        this.vault_value
                                            .update(cx, |i, cx| i.set_masked(checked, window, cx));
                                        cx.notify();
                                    })),
                            )
                            .child("Secret"),
                    )
                    .child(
                        Button::new("vault-save")
                            .secondary()
                            .small()
                            .rounded(crate::components::CONTROL)
                            .label("Save")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_vault_item(window, cx)),
                            ),
                    ),
            )
            .children(
                self.vault_error
                    .clone()
                    .map(|err| div().pt_1().text_xs().text_color(theme.danger).child(err)),
            )
    }

    fn render_categories(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let store = self.store.read(cx);
        let rows: Vec<_> = store
            .categories()
            .iter()
            .map(|category| {
                let (open, done) = store
                    .tasks()
                    .iter()
                    .filter(|t| t.categories.contains(&category.id))
                    .fold((0, 0), |(open, done), t| {
                        if t.is_done() {
                            (open, done + 1)
                        } else {
                            (open + 1, done)
                        }
                    });
                (category.clone(), open, done)
            })
            .collect();
        let empty = rows.is_empty();

        v_flex()
            .child(heading("Categories", theme))
            .children(rows.into_iter().map(|(category, open, done)| {
                let id = category.id;
                let group = SharedString::from(format!("category-row-{id}"));
                h_flex()
                    .id(("category-row", id))
                    .group(group.clone())
                    .gap_3()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .hover(|s| s.bg(theme.secondary))
                    .child(
                        div()
                            .id(("category-color", id))
                            .size_3()
                            .flex_none()
                            .rounded_full()
                            .bg(rgb(category.color))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store
                                    .update(cx, |store, cx| store.cycle_category_color(id, cx));
                            })),
                    )
                    .child(div().flex_1().text_sm().child(category.name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{open} open · {done} done")),
                    )
                    .child(
                        div()
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .child(
                                icon_button(
                                    ("category-delete", id),
                                    IconName::X,
                                    theme.danger,
                                    "Delete category",
                                )
                                .on_click({
                                    let name = category.name.clone();
                                    cx.listener(move |this, _, window, cx| {
                                        let store = this.store.clone();
                                        confirm_delete(
                                            window,
                                            cx,
                                            "Delete category?",
                                            format!(
                                                "“{name}” will be removed. Its tasks are kept."
                                            ),
                                            move |_, cx| {
                                                store.update(cx, |s, cx| s.delete_category(id, cx));
                                            },
                                        );
                                    })
                                }),
                            ),
                    )
            }))
            .when(empty, |c| {
                c.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("No categories yet."),
                )
            })
            .child(div().pt_3().child(field(&self.category_input, theme)))
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let section = self.section;
        let body = match section {
            Section::Preferences => self.render_preferences(&theme, cx),
            Section::Prompts => self.render_prompts(&theme, cx),
            Section::Workspaces => self.render_workspaces(&theme, cx),
            Section::Secrets => self.render_vault(&theme, cx),
            Section::General => self.render_general(&theme, cx),
            Section::Categories => self.render_categories(&theme, cx),
        };

        h_flex()
            .relative()
            .size_full()
            .items_stretch()
            .child(self.render_nav(&theme, cx))
            .child(
                div()
                    .id("settings-content")
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(fx::enter(
                        v_flex()
                            .w_full()
                            .max_w(px(640.))
                            .mx_auto()
                            .px_12()
                            .pt_12()
                            .pb_16()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(section.label()),
                            )
                            .child(
                                div()
                                    .pt_1()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(section.subtitle()),
                            )
                            .child(body),
                        ("settings-section", section as u64),
                        0,
                    )),
            )
            .child(
                div().absolute().top_3().right_3().child(
                    icon_button(
                        "settings-close",
                        IconName::X,
                        theme.muted_foreground,
                        "Close (Esc)",
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CloseSettings))),
                ),
            )
    }
}

/// A group title with a hairline under it.
fn heading(title: &'static str, theme: &Theme) -> Div {
    div()
        .mt_8()
        .mb_2()
        .pb_2()
        .border_b_1()
        .border_color(theme.border)
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .child(title)
}

/// A setting: label and optional description on the left, its control on the right.
fn row(
    label: &'static str,
    description: Option<impl Into<SharedString>>,
    control: impl IntoElement,
    theme: &Theme,
) -> Div {
    h_flex()
        .justify_between()
        .gap_6()
        .py_2()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().text_sm().child(label))
                .children(description.map(|d| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(d.into())
                })),
        )
        .child(div().flex_none().child(control))
}

/// A bordered pill around a text input.
fn field(input: &Entity<InputState>, theme: &Theme) -> Div {
    div()
        .px_3()
        .rounded_full()
        .border_1()
        .border_color(theme.border)
        .text_sm()
        .child(Input::new(input).appearance(false))
}

/// `~/…` for paths under the home folder; workspace roots are long otherwise.
fn tilde(path: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(|p| p.to_owned())) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
