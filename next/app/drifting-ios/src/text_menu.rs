//! iOS's own menu over text: `dr_ui::text_menu` through
//! `UIEditMenuInteraction`.
//!
//! UIKit builds the menu from what the text can do, and words 拷贝, 粘贴 and
//! 全选 itself; Drifting's own items stand after them. What is pasted this way
//! iOS gives without asking the author, which it does not when an app reads
//! the pasteboard by itself; so 粘贴 is UIKit's own command, and the
//! pasteboard is read inside it.
//!
//! The text is GPUI's and UIKit sees none of it. A view of ours lies over the
//! window, takes no touches, and stands in for it: it has the interaction,
//! says what the text can do now, and hears what was taken.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use dr_shell::Workspace;
use dr_ui::text_menu::{Edit, Item, Menu, System};
use gpui::{AnyWindowHandle, App, AppContext as _, AsyncApp, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{
    DefinedClass as _, MainThreadMarker, MainThreadOnly, Message as _, define_class, msg_send, sel,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    UIAction, UICommand, UIEditMenuConfiguration, UIEditMenuInteraction,
    UIEditMenuInteractionAnimating, UIEditMenuInteractionDelegate, UIEvent, UIMenu, UIMenuElement,
    UIPasteboard, UIView, UIViewAutoresizing,
};
use raw_window_handle::RawWindowHandle;

/// A touch that put the menu away is over by then.
const ONE_TOUCH: Duration = Duration::from_millis(400);

/// Text shows iOS's menu from now on.
pub fn init(cx: &mut App) {
    let system = Rc::new(EditMenu::default());
    dr_ui::text_menu::set_system(system.clone(), cx);
    cx.observe_new(move |_: &mut Workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        let Ok(RawWindowHandle::UiKit(raw)) =
            raw_window_handle::HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
        else {
            log::warn!("the window has no view to show a menu over");
            return;
        };
        let main = MainThreadMarker::new().expect("GPUI runs on the main thread");
        // SAFETY: GPUI's view, alive as long as its window, which is alive
        // here.
        let view = unsafe { raw.ui_view.cast::<UIView>().as_ref() };
        let host = Host::new(main, window.window_handle(), cx.to_async());
        host.setFrame(view.bounds());
        host.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
        view.addSubview(&host);
        host.addInteraction(ProtocolObject::from_ref(host.interaction()));
        system.0.replace(Some(host));
    })
    .detach();
}

#[derive(Default)]
struct EditMenu(RefCell<Option<Retained<Host>>>);

impl EditMenu {
    fn host(&self) -> Option<Retained<Host>> {
        self.0.borrow().clone()
    }
}

impl System for EditMenu {
    fn show(&self, menu: Menu, _: &mut Window, cx: &mut App) {
        // UIKit is asked between GPUI's updates.
        if let Some(host) = self.host() {
            cx.spawn(async move |_| host.show(menu)).detach();
        }
    }

    fn hide(&self, cx: &mut App) {
        if let Some(host) = self.host() {
            cx.spawn(async move |_| host.interaction().dismissMenu())
                .detach();
        }
    }

    fn up(&self) -> bool {
        self.host().is_some_and(|host| {
            let ivars = host.ivars();
            ivars.up.get()
                || ivars
                    .closed
                    .get()
                    .is_some_and(|at| at.elapsed() < ONE_TOUCH)
        })
    }
}

struct Ivars {
    window: AnyWindowHandle,
    cx: AsyncApp,
    interaction: OnceCell<Retained<UIEditMenuInteraction>>,
    menu: RefCell<Option<Menu>>,
    up: Cell<bool>,
    closed: Cell<Option<Instant>>,
}

define_class!(
    // SAFETY: UIView may be subclassed, and this one has no `Drop`.
    #[unsafe(super = UIView)]
    #[thread_kind = MainThreadOnly]
    #[name = "DriftingTextMenu"]
    #[ivars = Ivars]
    struct Host;

    unsafe impl NSObjectProtocol for Host {}

    impl Host {
        /// Every touch goes on to GPUI's view under this one.
        #[unsafe(method(pointInside:withEvent:))]
        fn point_inside(&self, _: CGPoint, _: Option<&UIEvent>) -> bool {
            false
        }

        #[unsafe(method(canPerformAction:withSender:))]
        fn can_perform(&self, action: Sel, _: Option<&AnyObject>) -> bool {
            self.edit_of(action).is_some()
        }

        #[unsafe(method(cut:))]
        fn cut(&self, _: Option<&AnyObject>) {
            self.take_edit(sel!(cut:));
        }

        #[unsafe(method(copy:))]
        fn copy(&self, _: Option<&AnyObject>) {
            self.take_edit(sel!(copy:));
        }

        #[unsafe(method(paste:))]
        fn paste(&self, _: Option<&AnyObject>) {
            self.take_edit(sel!(paste:));
        }

        #[unsafe(method(selectAll:))]
        fn select_all(&self, _: Option<&AnyObject>) {
            self.take_edit(sel!(selectAll:));
        }
    }

    unsafe impl UIEditMenuInteractionDelegate for Host {
        #[unsafe(method_id(editMenuInteraction:menuForConfiguration:suggestedActions:))]
        fn menu_for(
            &self,
            _: &UIEditMenuInteraction,
            _: &UIEditMenuConfiguration,
            suggested: &NSArray<UIMenuElement>,
        ) -> Option<Retained<UIMenu>> {
            self.build(suggested)
        }

        #[unsafe(method(editMenuInteraction:targetRectForConfiguration:))]
        fn target_rect(&self, _: &UIEditMenuInteraction, _: &UIEditMenuConfiguration) -> CGRect {
            self.over()
        }

        #[unsafe(method(editMenuInteraction:willPresentMenuForConfiguration:animator:))]
        fn will_present(
            &self,
            _: &UIEditMenuInteraction,
            _: &UIEditMenuConfiguration,
            _: &ProtocolObject<dyn UIEditMenuInteractionAnimating>,
        ) {
            self.ivars().up.set(true);
        }

        #[unsafe(method(editMenuInteraction:willDismissMenuForConfiguration:animator:))]
        fn will_dismiss(
            &self,
            _: &UIEditMenuInteraction,
            _: &UIEditMenuConfiguration,
            _: &ProtocolObject<dyn UIEditMenuInteractionAnimating>,
        ) {
            self.ivars().up.set(false);
            self.ivars().closed.set(Some(Instant::now()));
        }
    }
);

impl Host {
    fn new(main: MainThreadMarker, window: AnyWindowHandle, cx: AsyncApp) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(Ivars {
            window,
            cx,
            interaction: OnceCell::new(),
            menu: RefCell::new(None),
            up: Cell::new(false),
            closed: Cell::new(None),
        });
        // SAFETY: UIView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] }
    }

    fn interaction(&self) -> &UIEditMenuInteraction {
        self.ivars().interaction.get_or_init(|| {
            UIEditMenuInteraction::initWithDelegate(
                UIEditMenuInteraction::alloc(self.mtm()),
                Some(ProtocolObject::from_ref(self)),
            )
        })
    }

    fn show(&self, menu: Menu) {
        self.ivars().menu.replace(Some(menu));
        let over = self.over();
        let at = CGPoint::new(over.origin.x + over.size.width / 2.0, over.origin.y);
        // SAFETY: no identifier.
        let configuration = unsafe {
            UIEditMenuConfiguration::configurationWithIdentifier_sourcePoint(None, at, self.mtm())
        };
        self.interaction()
            .presentEditMenuWithConfiguration(&configuration);
    }

    /// What the menu stands clear of.
    fn over(&self) -> CGRect {
        self.ivars()
            .menu
            .borrow()
            .as_ref()
            .map_or(CGRect::ZERO, |menu| {
                let over = menu.over;
                CGRect::new(
                    CGPoint::new(
                        f32::from(over.origin.x).into(),
                        f32::from(over.origin.y).into(),
                    ),
                    CGSize::new(
                        f32::from(over.size.width).into(),
                        f32::from(over.size.height).into(),
                    ),
                )
            })
    }

    /// Where the menu has UIKit's `action`, when it does something now.
    fn edit_of(&self, action: Sel) -> Option<usize> {
        let edit = [Edit::Cut, Edit::Copy, Edit::Paste, Edit::SelectAll]
            .into_iter()
            .find(|&edit| selector(edit) == action)?;
        if edit == Edit::Paste && !something_copied() {
            return None;
        }
        let menu = self.ivars().menu.borrow();
        menu.as_ref()?
            .items
            .iter()
            .position(|item| *item == Item::Edit(edit))
    }

    fn take_edit(&self, action: Sel) {
        if let Some(ix) = self.edit_of(action) {
            self.take(ix);
        }
    }

    fn take(&self, ix: usize) {
        let ivars = self.ivars();
        let Some(take) = ivars.menu.borrow().as_ref().map(|menu| menu.take.clone()) else {
            return;
        };
        let taken = ivars
            .cx
            .clone()
            .update_window(ivars.window, |_, window, cx| take(ix, window, cx));
        if let Err(gone) = taken {
            log::warn!("nobody to take the menu's item: {gone}");
        }
    }

    /// The menu's items in their order: UIKit's own commands for the edits,
    /// and an action for each of ours.
    fn build(&self, suggested: &NSArray<UIMenuElement>) -> Option<Retained<UIMenu>> {
        let main = self.mtm();
        let mut theirs = Vec::new();
        commands(suggested, &mut theirs);
        log::debug!("the system offers {theirs:?}");
        let menu = self.ivars().menu.borrow();
        let mut children: Vec<Retained<UIMenuElement>> = Vec::new();
        for (ix, item) in menu.as_ref()?.items.iter().enumerate() {
            match item {
                Item::Edit(edit) => {
                    // SAFETY: a command always has an action.
                    let one = theirs
                        .iter()
                        .find(|command| unsafe { command.action() } == selector(*edit));
                    if let Some(command) = one {
                        children.push(Retained::into_super(command.clone()));
                    }
                }
                Item::Own(label) => {
                    let this = objc2::rc::Weak::from_retained(&self.retain());
                    let taken = RcBlock::new(move |_: std::ptr::NonNull<UIAction>| {
                        if let Some(this) = this.load() {
                            this.take(ix);
                        }
                    });
                    // SAFETY: the block is copied by the action.
                    let action = unsafe {
                        UIAction::actionWithTitle_image_identifier_handler(
                            &NSString::from_str(label),
                            None,
                            None,
                            RcBlock::as_ptr(&taken),
                            main,
                        )
                    };
                    children.push(Retained::into_super(action));
                }
            }
        }
        Some(UIMenu::menuWithChildren(
            &NSArray::from_retained_slice(&children),
            main,
        ))
    }
}

fn selector(edit: Edit) -> Sel {
    match edit {
        Edit::Cut => sel!(cut:),
        Edit::Copy => sel!(copy:),
        Edit::Paste => sel!(paste:),
        Edit::SelectAll => sel!(selectAll:),
    }
}

/// Asking whether there is something, and not what, needs no leave of the
/// author's.
fn something_copied() -> bool {
    let pasteboard = UIPasteboard::generalPasteboard();
    // SAFETY: the shared pasteboard, on the main thread.
    unsafe { pasteboard.hasStrings() || pasteboard.hasImages() }
}

/// Every command in `elements` and the menus among them.
fn commands(elements: &NSArray<UIMenuElement>, into: &mut Vec<Retained<UICommand>>) {
    for element in elements {
        match element.downcast::<UICommand>() {
            Ok(command) => into.push(command),
            Err(element) => {
                if let Ok(menu) = element.downcast::<UIMenu>() {
                    commands(&menu.children(), into);
                }
            }
        }
    }
}
