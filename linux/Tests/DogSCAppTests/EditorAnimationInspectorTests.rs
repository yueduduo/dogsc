use super::super::title_inspector::fixture;
use super::*;
use crate::{
    project::MotionTitle,
    title::{Face, Preset},
};

fn controls<T: IsA<gtk::Widget> + Clone>(widget: &impl IsA<gtk::Widget>) -> Vec<T> {
    fn visit<T: IsA<gtk::Widget> + Clone>(w: &gtk::Widget, out: &mut Vec<T>) {
        if let Ok(target) = w.clone().downcast::<T>() {
            out.push(target);
        }
        if let Some(parent) = w.downcast_ref::<gtk::Container>() {
            for child in parent.children() {
                visit(&child, out);
            }
        }
    }
    let mut out = Vec::new();
    visit(widget.upcast_ref(), &mut out);
    out
}

fn add(e: &mut Editor) {
    e.edit(0.5, |p| {
        let card = TitleCard {
            text: "第一步".into(),
            face: Face::Bold,
            ink: "#10203C".into(),
        };
        let i = p.add_title(card.clone(), 0.)?;
        let s = &mut p.stickers[i];
        s.html = Some(MotionTitle {
            style: Default::default(),
            name: "步骤.html".into(),
            original: card,
            duration: 1.,
            width: s.width,
        });
        Ok(())
    });
    e.tab(Tab::Sticker, Some(0));
    assert_eq!(e.selected_motion(), Some(0));
}

#[test]
fn gtk_motion_controls_update_artwork_toolbar_and_project() {
    let Some(f) = fixture::open() else { return };
    let (side, bar, original) = {
        let mut editor = f.state.borrow_mut();
        add(&mut editor);
        (
            editor.inspector.clone(),
            editor.motion_bar().unwrap(),
            editor.project.stickers[0].clone(),
        )
    };
    let current = || f.state.borrow().project.stickers[0].clone();
    let entries = controls::<gtk::Entry>(&side);
    let input = entries.iter().find(|e| e.text() == "第一步").unwrap();
    input.set_text("保存到相册");
    input.emit_activate();
    assert_eq!(card(&current()).text, "保存到相册");
    assert_ne!(current().image, original.image);
    let fresh = current();
    input.set_text("    ");
    input.emit_activate();
    assert_eq!(current(), fresh);
    assert_eq!(input.text(), "保存到相册");

    let tools = controls::<gtk::Button>(&bar);
    let tool = |hint: &str| {
        tools
            .iter()
            .find(|b| b.tooltip_text().as_deref() == Some(hint))
            .unwrap()
    };
    tool("粗体").emit_clicked();
    assert_eq!(style(&current()).bold, Some(false));
    assert_ne!(current().image, fresh.image);
    let bold = controls::<gtk::ToggleButton>(&side)
        .into_iter()
        .find(|b| b.style_context().has_class("motion-bold"))
        .unwrap();
    assert!(!bold.is_active());
    let ink = entries.iter().find(|e| e.text() == "#10203C").unwrap();
    ink.set_text("#123abc");
    ink.emit_activate();
    assert_eq!(card(&current()).ink, "#123ABC");
    let swatch = controls::<gtk::ColorButton>(&bar).remove(0);
    assert_eq!(subtitles::hex(&swatch), "#123ABC");
    let buttons = controls::<gtk::Button>(&side);
    let add_color = buttons
        .iter()
        .find(|b| b.style_context().has_class("motion-add"))
        .unwrap();
    add_color.emit_clicked();
    assert_eq!(style(&current()).fill.as_deref(), Some("#FFFFFF"));
    let path = current().image;
    let pixbuf = Pixbuf::from_file(&path).unwrap();
    assert_eq!(&pixbuf.read_pixel_bytes()[..3], &[255, 255, 255]);

    let sliders = controls::<gtk::Scale>(&side);
    assert_eq!(sliders.len(), 3);
    let history = f.state.borrow().back.len();
    sliders[1].set_value(60.);
    sliders[1].set_value(70.);
    assert_eq!(current().opacity, 0.7);
    assert_eq!(f.state.borrow().back.len(), history + 1);
    tool("显示或隐藏文字").emit_clicked();
    assert_eq!(current().opacity, 0.);
    assert_eq!(style(&current()).hidden_opacity, Some(0.7));
    sliders[1].set_value(80.);
    assert_eq!(current().opacity, 0.);
    tool("显示或隐藏文字").emit_clicked();
    assert_eq!(current().opacity, 0.8);
    sliders[2].set_value(120.);
    assert!((current().width - original.width * 1.2).abs() < 1e-8);
    assert_eq!(current().image, path);
    let menus = controls::<gtk::ComboBoxText>(&side);
    assert_eq!(menus.len(), 4);
    menus[1].set_active(Some(3));
    menus[2].set_active(Some(1));
    assert_eq!(current().motion.animation, Preset::SlideLeft);
    assert_eq!(current().motion.exit_animation, Some(Preset::None));
    f.state
        .borrow_mut()
        .change_motion(0, "动效字体", |s, _| {
            style_mut(s).family = "Monospace".into()
        })
        .unwrap();
    assert_ne!(current().image, path);
    assert!(f.state.borrow_mut().save());
    let loaded = Project::load(&f.root).unwrap();
    assert_eq!(loaded.stickers[0].html, current().html);
    assert_eq!(loaded.stickers[0].title, current().title);
    assert_eq!(loaded.stickers[0].motion, current().motion);

    let restore = buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("恢复文字样式"))
        .unwrap();
    restore.emit_clicked();
    assert_eq!(style(&current()), &MotionTextStyle::default());
    assert_eq!(card(&current()).text, "保存到相册");
    assert_eq!(current().image, fresh.image);
    let reset = buttons
        .iter()
        .find(|b| b.label().as_deref() == Some("恢复模板布局与时长"))
        .unwrap();
    reset.emit_clicked();
    assert_eq!(current().end, 1.);
    assert!((current().x + current().width / 2. - 0.5).abs() < 1e-8);
    assert!((current().y + current().height / 2. - 0.5).abs() < 1e-8);
    f.state.borrow_mut().tab(Tab::Clip, None);
    assert!(bar.children().is_empty());
    assert!(!bar.is_visible());
    let before = current();
    input.set_text("旧控件");
    input.emit_activate();
    assert_eq!(before, current());
    f.state.borrow_mut().save();
    f.window.close();
}

#[test]
fn motion_drag_lock_undo_and_validation() {
    let Some(f) = fixture::open() else { return };
    let mut e = f.state.borrow_mut();
    add(&mut e);
    let before = e.project.stickers[0].clone();
    let count = || fs::read_dir(f.root.join("assets")).unwrap().count();
    let files = count();
    e.toggle_lock(Tab::Sticker);
    assert!(e
        .change_motion(0, "动效文字", |s, _| card_mut(s).text = "拒绝".into())
        .is_err());
    e.move_motion(0, [0.2, 0.3, 0.25, 0.1]);
    assert_eq!(e.project.stickers[0], before);
    assert_eq!(count(), files);
    e.toggle_lock(Tab::Sticker);
    e.move_motion(0, [0.2, 0.3, 0.25, 0.1]);
    let after = e.project.stickers[0].clone();
    assert_eq!(after.width, 0.25);
    assert!((after.x - 0.2).abs() < 1e-9);
    assert_eq!(after.image, before.image);
    e.toggle_lock(Tab::Sticker);
    e.undo();
    assert_eq!(e.project.stickers[0], after);
    e.toggle_lock(Tab::Sticker);
    e.undo();
    assert_eq!(e.project.stickers[0], before);
    e.redo();
    assert_eq!(e.project.stickers[0], after);
    e.tab(Tab::Sticker, Some(0));
    assert!(e
        .change_motion(0, "动效填色", |s, _| style_mut(s).fill =
            Some("bad".into()))
        .is_err());
    assert_eq!(e.project.stickers[0], after);
    assert_eq!(count(), files);
    assert!(e.save());
    drop(e);
    f.window.close();
}

#[test]
fn legacy_motion_metadata_defaults_and_invalid_values() {
    let mut metadata = serde_json::json!({"name":"steps.html","original":{"text":"DogSC","face":"bold","ink":"#132456"},"duration":3.0,"width":0.43});
    let old: MotionTitle = serde_json::from_value(metadata.clone()).unwrap();
    assert_eq!(*old.style, MotionTextStyle::default());
    for bad in [
        serde_json::json!({"fill":"#fffffg"}),
        serde_json::json!({"family":"a\nb"}),
        serde_json::json!({"hiddenOpacity":1.1}),
        serde_json::json!({"scale":0.}),
    ] {
        metadata["style"] = bad;
        let m: MotionTitle = serde_json::from_value(metadata.clone()).unwrap();
        assert!(m.style.validate().is_err());
    }
}
