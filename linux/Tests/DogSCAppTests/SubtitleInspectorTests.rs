use super::super::title_inspector::fixture;
use super::*;

#[test]
fn add_uses_next_gap_and_secondary_split_keeps_words() {
    let mut p = Project::new(
        PathBuf::new(),
        Source {
            duration: 6.,
            ..Source::default()
        },
    );
    for (start, end) in [(0., 1.), (1., 1.4), (2.8, 5.98)] {
        p.cues.push(Cue {
            start,
            end,
            text: "已占用".into(),
        });
    }
    assert_eq!(new_range(&p, 0.5), Some((1.4, 2.8)));
    assert_eq!(new_range(&p, 5.), None);
    assert_eq!(
        split_translation("Good morning!", 0.4),
        ("Good".into(), "morning!".into())
    );
    assert_eq!(split_translation("英", 0.2), ("英".into(), String::new()));
}

fn visit(widget: &gtk::Widget, action: &mut impl FnMut(&gtk::Widget)) {
    action(widget);
    if let Some(area) = widget.downcast_ref::<gtk::Container>() {
        for item in area.children() {
            visit(&item, action);
        }
    }
}

fn component(root: &impl IsA<gtk::Widget>, class: &str) -> gtk::Widget {
    let mut found = None;
    visit(root.upcast_ref(), &mut |w| {
        if w.style_context().has_class(class) && w.is_mapped() {
            found = Some(w.clone());
        }
    });
    found.unwrap_or_else(|| panic!("missing visible {class}"))
}

// Draw the real control at 2x. Bounds are measured on the painted path rather
// than the larger accessible target (especially for GtkSwitch).
fn ink_size(control: &gtk::Widget) -> (i32, i32) {
    let (width, height) = (
        2 * control.allocated_width(),
        2 * control.allocated_height(),
    );
    let mut surface = ImageSurface::create(Format::A8, width, height).unwrap();
    {
        let cr = Context::new(&surface).unwrap();
        cr.scale(2., 2.);
        control.draw(&cr);
    }
    let stride = surface.stride();
    let pixels = surface.data().unwrap();
    let (mut left, mut top, mut right, mut bottom) = (width, height, -1, -1);
    for y in 0..height {
        for x in 0..width {
            if pixels[(y * stride + x) as usize] >= 112 {
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
    }
    (right - left + 1, bottom - top + 1)
}

#[test]
fn gtk_subtitle_glyphs_and_controls_at_retina_scale() {
    let Some(f) = fixture::open() else {
        return;
    };
    let (library, side) = {
        let mut e = f.state.borrow_mut();
        e.tab(Tab::Subtitle, None);
        e.add_subtitle();
        (e.panel.clone(), e.inspector.clone())
    };
    let settle = || {
        for _ in 0..20 {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            thread::sleep(Duration::from_millis(5));
        }
    };
    settle();
    let family = component(&side, "cue-family")
        .downcast::<gtk::Overlay>()
        .unwrap();
    let arrow = component(&family, "chevron-down");
    assert!(family.is_overlay_pass_through(&arrow));
    let section = component(&side, "cue-disclosure");
    for (name, icon, width, height) in [
        ("plus", component(&library, "plus"), 13, 13),
        ("more", component(&library, "ellipsis"), 16, 4),
        ("collapsed", component(&library, "chevron-right"), 6, 10),
        ("subtitle", component(&section, "subtitle"), 20, 16),
        ("expanded", component(&section, "chevron-down"), 10, 6),
        ("font family", arrow, 8, 5),
        ("trash", component(&side, "trash"), 15, 14),
        ("language switch", component(&side, "cue-language"), 47, 27),
    ] {
        let (w, h) = ink_size(&icon);
        assert!(
            (w - width).abs() <= 1 && (h - height).abs() <= 1,
            "{name} has {w} × {h} ink, expected {width} × {height}"
        );
    }
    let toggle = section.downcast::<gtk::ToggleButton>().unwrap();
    toggle.emit_clicked();
    settle();
    assert!(!family.is_mapped());
    assert!(component(&toggle, "chevron-right").is_mapped());
    toggle.emit_clicked();
    settle();
    assert!(family.is_mapped());
    assert!(component(&toggle, "chevron-down").is_mapped());
    f.window.close();
}

#[test]
fn gtk_subtitle_bilingual_live_styles_lock_time_split_save_and_delete() {
    let Some(f) = fixture::open() else {
        return;
    };
    let state = &f.state;
    {
        let mut e = state.borrow_mut();
        e.tab(Tab::Subtitle, None);
        e.toggle_lock(Tab::Subtitle);
        e.add_subtitle();
        assert!(e.project.cues.is_empty());
        e.toggle_lock(Tab::Subtitle);
        e.add_subtitle();
        assert_eq!(e.selected, Some(0));
    }
    let (inline, primary, second, translation, control, right) = {
        let editor = state.borrow();
        let panel = editor.subtitle_panel.borrow();
        let panel = panel.as_ref().unwrap();
        let fields = panel.fields.as_ref().unwrap();
        (
            fields.inline.clone(),
            fields.primary.clone(),
            fields.secondary.clone(),
            fields.translation.clone(),
            panel.styles[0].clone(),
            panel.styles[1].clone(),
        )
    };
    inline.set_text("早上好呀");
    assert_eq!(primary.text(), "早上好呀");
    second.set_text("Good morning");
    primary.set_text("早上好啊");
    assert_eq!(inline.text(), "早上好啊");
    assert_eq!(
        state.borrow().project.cues[0].text,
        "早上好啊\nGood morning"
    );
    control.code.set_text("#abcD12");
    control.code.emit_activate();
    assert_eq!(right.code.text(), "#ABCD12");
    right.code.set_text("bad");
    right.code.emit_activate();
    assert_eq!(right.code.text(), "#ABCD12");
    right.size.set_value(4.);
    control.background.set_value(81.);
    right.margin.set_value(8.);
    control.bold.set_active(false);
    assert!(!right.bold.is_active());
    assert!(right.family.set_active_id(Some("Sans")));
    assert_eq!(control.family.active_id().unwrap(), "Sans");
    for (button, (id, _)) in right.modes.iter().zip(ENTRANCES) {
        button.emit_clicked();
        assert!(button.is_active());
        assert_eq!(state.borrow().project.subtitle.entrance, id);
        assert_eq!(control.modes.iter().filter(|b| b.is_active()).count(), 1);
    }
    right.secondary.set_active(false);
    assert!(!translation.is_visible());
    assert!(!control.secondary.is_active());
    control.secondary.set_active(true);
    assert!(translation.is_visible());
    {
        let mut e = state.borrow_mut();
        let style = &e.project.subtitle;
        assert_eq!(style.color, "#ABCD12");
        assert_eq!(style.font_scale, 0.04);
        assert_eq!(style.bottom_margin, 0.08);
        assert_eq!(style.background_opacity, 0.81);
        assert!(style.show_secondary);
        e.toggle_lock(Tab::Subtitle);
    }
    primary.set_text("不会提交");
    control.size.set_value(8.);
    assert_eq!(primary.text(), "早上好啊");
    assert_eq!(control.size.value(), 4.);
    state.borrow_mut().toggle_lock(Tab::Subtitle);

    let side = state.borrow().inspector.clone();
    let mut popup = None;
    visit(side.upcast_ref(), &mut |w| {
        if let Some(menu) = w.downcast_ref::<gtk::MenuButton>() {
            popup = menu.popover();
        }
    });
    let mut spins = Vec::new();
    let mut save = None;
    visit(popup.as_ref().unwrap().upcast_ref(), &mut |w| {
        if let Some(ctrl) = w.downcast_ref::<gtk::SpinButton>() {
            spins.push(ctrl.clone());
        }
        if let Some(button) = w.downcast_ref::<gtk::Button>() {
            if button.label().as_deref() == Some("应用时间") {
                save = Some(button.clone());
            }
        }
    });
    let save = save.unwrap();
    assert_eq!(spins.len(), 2);
    spins[0].set_value(0.4);
    spins[1].set_value(0.2);
    save.emit_clicked();
    assert_eq!(state.borrow().project.cues[0].start, 0.);
    spins[1].set_value(1.6);
    save.emit_clicked();
    assert_eq!(state.borrow().project.cues[0].start, 0.4);
    let inline = state
        .borrow()
        .subtitle_panel
        .borrow()
        .as_ref()
        .unwrap()
        .fields
        .as_ref()
        .unwrap()
        .inline
        .clone();
    inline.set_position(2);
    inline.emit_activate();
    {
        let mut e = state.borrow_mut();
        assert_eq!(e.project.cues.len(), 2);
        assert_eq!(e.project.cues[0].text, "早上\nGood");
        assert_eq!(e.project.cues[1].text, "好啊\nmorning");
        assert_eq!(e.project.cues[0].end, 1.);
        assert_eq!(e.project.cues[1].start, 1.);
        assert_eq!(e.selected, Some(1));
        assert!(e.save());
        let reopened = Project::load(&f.root).unwrap();
        assert_eq!(reopened.subtitle, e.project.subtitle);
        assert_eq!(reopened.cues, e.project.cues);
    }
    let mut delete = None;
    visit(side.upcast_ref(), &mut |w| {
        if let Some(b) = w.downcast_ref::<gtk::Button>() {
            if b.label().as_deref() == Some("删除字幕") {
                delete = Some(b.clone());
            }
        }
    });
    delete.unwrap().emit_clicked();
    assert_eq!(state.borrow().project.cues.len(), 1);
    state.borrow_mut().undo();
    assert_eq!(state.borrow().project.cues.len(), 2);
    f.window.close();
}
