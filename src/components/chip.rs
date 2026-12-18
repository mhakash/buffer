use gpui_kit::{
    ElementId, Hsla, ParentElement, SharedString, Styled, div, prelude::FluentBuilder, px,
};
use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Selectable, Sizable, Theme,
        button::{Button, ButtonRounded, ButtonVariants},
        h_flex,
        tag::Tag,
    },
};

/// Radius of small controls: chips and icon buttons (`themes/buffer.json` `radius` is 8).
pub const CONTROL: ButtonRounded = ButtonRounded::Size(px(8.));

/// Flat, selectable chip with an optional colored dot.
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    dot: Option<Hsla>,
    selected: bool,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .rounded(CONTROL)
        .selected(selected)
        .when_some(dot, |this, color| {
            this.child(div().size_2().rounded_full().bg(color))
        })
        .child(label.into())
}

/// Icon-only ghost button for row actions.
pub fn icon_button(
    id: impl Into<ElementId>,
    name: IconName,
    color: Hsla,
    tooltip: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .rounded(CONTROL)
        .icon(Icon::new(name).text_color(color))
        .tooltip(tooltip)
}

/// Non-interactive tag for a category or status: neutral surface, the data-driven `color` only
/// on its dot.
pub fn category_tag(label: impl Into<SharedString>, color: Hsla, theme: &Theme) -> Tag {
    Tag::custom(theme.secondary, theme.foreground, theme.border)
        .rounded(px(6.))
        .px_2()
        .child(
            h_flex()
                .gap_1()
                .child(div().flex_none().size_1p5().rounded_full().bg(color))
                .child(label.into()),
        )
}
