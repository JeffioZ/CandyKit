//! CandyKit v4 reusable UI component kit — split by concern:
//! - `mod`: Dynamic-dispatch layout helpers (`ContainerDynExt`, `SheetDynExt`, `DialogDynExt`, `EmptyDynExt`, `DropdownMenuDynExt`, `UiDynExt`, `TagTone`)
//! - `graphics`: Brand emblem and solar timeline vector renderers
//! - `cards`: L1/Sheet cards, setting rows, tags, chips, and banners
//! - `controls`: Time/int/date/select inputs, icon buttons, app icons, and path boxes

mod cards;
mod controls;
mod graphics;

pub use cards::*;
pub use controls::*;
pub use graphics::*;

use std::hash::Hash;

use cpui::{
    Align, Color, ColorStop, Container, Date, Dialog, DropdownMenu, Empty, FillRule, Font,
    FontWeight, GradientShape, IconName, Key, LineCap, LineJoin, Path, Rect, Response, Sheet, Side,
    Sizing, StrokeStyle, Theme, Time, Tone, Ui,
};

use super::tokens::{
    CandyPalette, FS_BODY, FS_CTRL, FS_META, FS_MODAL, FS_SUB, R_CARD, R_CTRL, R_SHEET_CARD, decel,
};

/// Single non-generic instantiation of `Container::children` so hundreds of
/// call-site closures do not each monomorphize `Container::place` + `Ui::nested`.
#[inline(never)]
fn place_container<'a>(container: Container<'_, 'a>, body: &mut dyn FnMut(&mut Ui<'a>)) {
    container.children(|ui| body(ui));
}

#[inline(never)]
fn place_container_response<'a>(
    container: Container<'_, 'a>,
    body: &mut dyn FnMut(&mut Ui<'a>),
) -> Response {
    container.children_with_response(|ui| body(ui)).1
}

#[inline(never)]
fn place_sheet<'a>(sheet: Sheet<'_, 'a>, body: &mut dyn FnMut(&mut Ui<'a>)) -> bool {
    sheet.children(|ui| body(ui)).is_some()
}

#[inline(never)]
fn place_dialog<'a>(dialog: Dialog<'_, 'a>, body: &mut dyn FnMut(&mut Ui<'a>)) -> bool {
    dialog.children(|ui| body(ui)).is_some()
}

#[inline(never)]
fn place_empty<'a>(empty: Empty<'_, 'a>, body: &mut dyn FnMut(&mut Ui<'a>)) {
    empty.children(|ui| body(ui));
}

#[inline(never)]
fn place_dropdown_menu<'a>(menu: DropdownMenu<'_, 'a>, body: &mut dyn FnMut(&mut Ui<'a>)) {
    menu.children(|ui| body(ui));
}

#[inline(never)]
fn place_with_theme<'a>(ui: &mut Ui<'a>, theme: Theme, body: &mut dyn FnMut(&mut Ui<'a>)) {
    ui.with_theme(theme, |ui| body(ui));
}

/// Type-erased `Container::children` / `children_with_response` helpers that
/// prevent per-closure monomorphization bloat in release binaries.
pub trait ContainerDynExt<'a>: Sized {
    fn body(self, f: impl FnOnce(&mut Ui<'a>));
    fn body_with_response(self, f: impl FnOnce(&mut Ui<'a>)) -> Response;
    /// Applies unified hover/active styling for clickable `L1` card rows,
    /// adding a zero-shift `1px` system highlight border in Windows High Contrast.
    fn row_interactive(self, p: &CandyPalette) -> Self;
}

impl<'a> ContainerDynExt<'a> for Container<'_, 'a> {
    #[inline]
    fn body(self, f: impl FnOnce(&mut Ui<'a>)) {
        let mut slot = Some(f);
        place_container(self, &mut |ui| {
            if let Some(f) = slot.take() {
                f(ui);
            }
        });
    }

    #[inline]
    fn body_with_response(self, f: impl FnOnce(&mut Ui<'a>)) -> Response {
        let mut slot = Some(f);
        place_container_response(self, &mut |ui| {
            if let Some(f) = slot.take() {
                f(ui);
            }
        })
    }

    #[inline]
    fn row_interactive(self, p: &CandyPalette) -> Self {
        let p = *p;
        if crate::theme::contrast::active() {
            self.border(1.0, p.l1)
                .hover(move |s| s.bg(p.row_hover).border(1.0, p.primary))
                .active(move |s| s.bg(p.row_active).border(1.0, p.primary))
        } else {
            self.hover(move |s| s.bg(p.row_hover))
                .active(move |s| s.bg(p.row_active))
        }
    }
}

/// Type-erased `Sheet::children` helper so drawer sheets share one modal instantiation.
pub trait SheetDynExt<'a>: Sized {
    fn body(self, f: impl FnOnce(&mut Ui<'a>)) -> bool;
}

impl<'a> SheetDynExt<'a> for Sheet<'_, 'a> {
    #[inline]
    fn body(self, f: impl FnOnce(&mut Ui<'a>)) -> bool {
        let mut slot = Some(f);
        place_sheet(self, &mut |ui| {
            if let Some(f) = slot.take() {
                f(ui);
            }
        })
    }
}

/// Type-erased `Dialog::children` helper so modal dialogs share one instantiation.
pub trait DialogDynExt<'a>: Sized {
    fn body(self, f: impl FnOnce(&mut Ui<'a>)) -> bool;
}

impl<'a> DialogDynExt<'a> for Dialog<'_, 'a> {
    #[inline]
    fn body(self, f: impl FnOnce(&mut Ui<'a>)) -> bool {
        let mut slot = Some(f);
        place_dialog(self, &mut |ui| {
            if let Some(f) = slot.take() {
                f(ui);
            }
        })
    }
}

/// Type-erased `Empty::children` helper so empty states share one `Ui::nested` instantiation.
pub trait EmptyDynExt<'a>: Sized {
    fn body(self, f: impl FnOnce(&mut Ui<'a>));
}

impl<'a> EmptyDynExt<'a> for Empty<'_, 'a> {
    #[inline]
    fn body(self, f: impl FnOnce(&mut Ui<'a>)) {
        let mut slot = Some(f);
        place_empty(self, &mut |ui| {
            if let Some(f) = slot.take() {
                f(ui);
            }
        });
    }
}

/// Type-erased `DropdownMenu::children` helper so popup menus share one instantiation.
pub trait DropdownMenuDynExt<'a>: Sized {
    fn body(self, f: impl FnOnce(&mut Ui<'a>));
}

impl<'a> DropdownMenuDynExt<'a> for DropdownMenu<'_, 'a> {
    #[inline]
    fn body(self, f: impl FnOnce(&mut Ui<'a>)) {
        let mut slot = Some(f);
        place_dropdown_menu(self, &mut |ui| {
            if let Some(f) = slot.take() {
                f(ui);
            }
        });
    }
}

/// Type-erased `Ui::with_theme` helper.
pub trait UiDynExt<'a> {
    fn with_theme_body(&mut self, theme: Theme, f: impl FnOnce(&mut Ui<'a>));
}

impl<'a> UiDynExt<'a> for Ui<'a> {
    #[inline]
    fn with_theme_body(&mut self, theme: Theme, f: impl FnOnce(&mut Ui<'a>)) {
        let mut slot = Some(f);
        place_with_theme(self, theme, &mut |ui| {
            if let Some(f) = slot.take() {
                f(ui);
            }
        });
    }
}

/// Semantic tone for native `cpui::Badge`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TagTone {
    Neutral,
    Primary,
    Success,
    Warning,
    Error,
}
