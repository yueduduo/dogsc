use super::*;

fn fitted(display: Size<Pixels>) -> (Size<Pixels>, Size<Pixels>) {
    let dimension = |available: Pixels, min: f32| {
        let space = f32::from(available);
        (
            px(490_f32.min((space - 48.).max(min)).min(space)),
            px(min.min(space)),
        )
    };
    let (w, mw) = dimension(display.width, 462.);
    let (h, mh) = dimension(display.height, 396.);
    (size(w, h), size(mw, mh))
}

const TITLE: &str = "体验设置 · DogSC";
fn center(
    screen: Bounds<Pixels>,
    owner: Option<Bounds<Pixels>>,
    dims: Size<Pixels>,
) -> Point<Pixels> {
    let visible = owner
        .filter(|r| screen.intersects(r))
        .map_or(screen, |r| screen.intersect(&r));
    let p = Bounds::centered_at(visible.center(), dims).origin;
    point(
        p.x.round().clamp(
            screen.left(),
            (screen.right() - dims.width).max(screen.left()),
        ),
        p.y.round().clamp(
            screen.top(),
            (screen.bottom() - dims.height).max(screen.top()),
        ),
    )
}
impl Workspace {
    pub(in crate::workspace) fn settings_backdrop(&self, root: Div) -> Div {
        root.when_some(self.experience, |d, win| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x0000002e))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = win.update(cx, |s, w, _| {
                            if s.prompt.is_none() {
                                w.remove_window()
                            } else {
                                w.activate_window()
                            }
                        });
                    }),
            )
        })
    }
}

pub(in crate::workspace) fn window_closed(cx: &mut App) {
    cx.defer(|cx| {
        let handles = cx.windows();
        let settings = handles.iter().find_map(|w| w.downcast::<SettingsView>());
        if let Some(win) = settings {
            if handles.len() == 1
                || win.read(cx).is_ok_and(|s| {
                    s.owner
                        .is_some_and(|id| !handles.iter().any(|h| h.window_id() == id))
                })
            {
                let _ = win.update(cx, |_, w, _| w.remove_window());
            }
        } else {
            for win in handles.iter().filter_map(|w| w.downcast::<Workspace>()) {
                let _ = win.update(cx, |s, _, cx| {
                    if s.experience.take().is_some() {
                        cx.notify()
                    }
                });
            }
        }
    })
}

pub(in crate::workspace) fn open(section: Section, cx: &mut App) -> ProjectResult<()> {
    let owner = cx.active_window().and_then(|w| w.downcast::<Workspace>());
    // The source editor is borrowed throughout the click. Defer reading its
    // bounds and opening/updating the settings window until GPUI releases it,
    // so the dialog starts centered over the editor on frame 0 instead of
    // popping in at a WM-chosen corner and jumping on the next frame.
    cx.defer(move |cx| {
        let mut package = None;
        let mut editor_bounds = None;
        let id = owner.map(|h| h.window_id());
        if let Some(handle) = owner {
            let _ = handle.update(cx, |e, w, _| {
                package = Some(e.project.root.clone());
                editor_bounds = Some(w.bounds());
            });
        }
        let screen = desktop::current(cx);
        let (preferred, min) = fitted(screen.bounds.size);
        let win = if let Some(existing) = cx
            .windows()
            .into_iter()
            .find_map(|w| w.downcast::<SettingsView>())
        {
            if existing
                .update(cx, |s, w, cx| {
                    s.recorder = recorder::Settings::load();
                    s.current_package = package.clone();
                    s.owner = id;
                    s.navigate(section, w, cx);
                    if !w.is_maximized() && !w.is_fullscreen() {
                        placement::place(
                            TITLE,
                            w,
                            center(screen.bounds, editor_bounds, w.viewport_size()),
                        );
                    }
                    w.activate_window();
                })
                .is_err()
            {
                return;
            }
            existing
        } else {
            let transparent = placement::composited();
            let origin = center(screen.bounds, editor_bounds, preferred);
            let kind = if owner.is_some() {
                WindowKind::Floating
            } else {
                WindowKind::Normal
            };
            let Ok(created) = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, preferred))),
                    window_min_size: Some(size(
                        min.width * screen.scale,
                        min.height * screen.scale,
                    )),
                    titlebar: None,
                    kind,
                    window_decorations: Some(WindowDecorations::Client),
                    window_background: if transparent {
                        WindowBackgroundAppearance::Transparent
                    } else {
                        WindowBackgroundAppearance::Opaque
                    },
                    app_id: Some("dogsc".into()),
                    ..Default::default()
                },
                move |w, cx| {
                    w.set_window_title(TITLE);
                    cx.new(|cx| {
                        let prefs = preferences::current();
                        let mut view = SettingsView {
                            section,
                            owner: id,
                            transparent,
                            entered: None,
                            dark: prefs.dark,
                            recorder: recorder::Settings::load(),
                            prefs,
                            status: String::new(),
                            shown: None,
                            current_package: package,
                            ai: Default::default(),
                            cache: Default::default(),
                            editor: Default::default(),
                            general: Default::default(),
                            recording: Default::default(),
                            focus: cx.focus_handle(),
                            field: Default::default(),
                            prompt: None,
                            shortcuts: Default::default(),
                            scroll: std::array::from_fn(|_| ScrollHandle::new()),
                        };
                        view.navigate(section, w, cx);
                        cx.defer_in(w, move |_, w, _| {
                            placement::set_icon(Some(TITLE));
                            if !w.is_maximized() && !w.is_fullscreen() {
                                placement::place(
                                    TITLE,
                                    w,
                                    center(screen.bounds, editor_bounds, w.viewport_size()),
                                );
                            }
                        });
                        cx.observe_window_activation(w, |s: &mut SettingsView, w, cx| {
                            if w.is_window_active() {
                                s.recorder = recorder::Settings::load();
                                if s.section == Section::Permissions {
                                    s.init_general(w, cx)
                                }
                                cx.notify()
                            }
                        })
                        .detach();
                        cx.observe_window_appearance(w, |_, w, cx| {
                            appearance_changed(w.appearance(), cx)
                        })
                        .detach();
                        view
                    })
                },
            ) else {
                return;
            };
            created
        };
        for handle in cx
            .windows()
            .iter()
            .filter_map(|w| w.downcast::<Workspace>())
        {
            let _ = handle.update(cx, |e, _, cx| {
                e.experience = (Some(handle.window_id()) == id).then_some(win);
                cx.notify()
            });
        }
        let _ = win.update(cx, |_, w, _| w.activate_window());
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn center_on_visible_part_of_editor_and_clamp_to_monitor() {
        let screen = Bounds::new(point(px(300.), px(20.)), size(px(1440.), px(900.)));
        let size = size(px(490.), px(490.));
        let mut parent = Bounds::new(point(px(340.), px(48.)), gpui::size(px(1170.), px(765.)));
        assert_eq!(
            center(screen, Some(parent), size),
            point(px(680.), px(186.))
        );
        parent.origin = point(px(1580.), px(908.));
        assert_eq!(
            center(screen, Some(parent), size),
            point(px(1250.), px(430.))
        );
        parent.origin.x = px(-2000.);
        assert_eq!(
            center(screen, Some(parent), size),
            center(screen, None, size)
        );
    }
    #[test]
    fn settings_fit_logical_desktop_and_keep_close_button_visible() {
        for (w, h, ew, eh) in [
            (1920., 1080., 490., 490.),
            (512., 480., 464., 432.),
            (464., 401., 462., 396.),
            (390., 350., 390., 350.),
        ] {
            let (size, min) = fitted(size(px(w), px(h)));
            assert_eq!((size.width, size.height), (px(ew), px(eh)));
            assert!(min.width <= size.width && min.height <= size.height);
        }
    }
}
