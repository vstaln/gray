use gpui_kit::base::TextSelection;
use gpui_kit::component::menu::{ContextMenu, ContextMenuExt, PopupMenuItem};
use gpui_kit::*;

use crate::app::Gray;

pub fn selectable<E: ParentElement + InteractiveElement + IntoElement + Styled + 'static>(
    on: E,
    side: usize,
    cx: &mut Context<Gray>,
) -> ContextMenu<E> {
    let me = cx.weak_entity();
    on.context_menu(move |menu, window, cx| {
        let text = TextSelection::selected_text(window, cx);
        if text.trim().is_empty() {
            return menu;
        }
        let (me, copied) = (me.clone(), text.clone());
        menu.item(
            PopupMenuItem::new("Add to message").on_click(move |_, window, cx| {
                let _ = me.update(cx, |this, cx| {
                    TextSelection::clear(window, cx);
                    this.at = side;
                    this.quote(&text, window, cx);
                });
            }),
        )
        .item(
            PopupMenuItem::new("Copy")
                .on_click(move |_, _, cx| crate::chat::flash::copy(copied.clone(), cx)),
        )
    })
}
