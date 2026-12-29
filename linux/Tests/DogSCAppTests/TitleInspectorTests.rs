use super::*;

fn fill(text: &'static str, response: Response) {
    glib::timeout_add_local_once(Duration::from_millis(90), move || {
        let dialog = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Dialog>().ok())
            .find(|d| d.is_visible())
            .unwrap();
        let widgets = dialog.content_area().children();
        let entry = widgets
            .iter()
            .find_map(|w| w.clone().downcast::<gtk::Entry>().ok())
            .unwrap();
        entry.set_text(text);
        let menus: Vec<_> = widgets
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Box>().ok())
            .flat_map(|b| b.children())
            .filter_map(|w| w.downcast::<gtk::ComboBoxText>().ok())
            .collect();
        menus[0].set_active(Some(2)); // chapter
        menus[1].set_active(Some(2)); // pop
        menus[2].set_active(Some(1)); // disable exit
        menus[3].set_active(Some(2)); // smootherstep
        dialog.response(response);
    });
}

#[test]
fn gtk_title_edit_cancel_undo_and_reopen() {
    let Some(fixture) = fixture::open() else {
        return;
    };
    let fixture::Fixture {
        root,
        window,
        state,
        ..
    } = fixture;
    let mut editor = state.borrow_mut();
    editor.tab(Tab::Sticker, None);
    editor.locked_tracks.push(Tab::Sticker);
    editor.add_title();
    assert!(editor.project.stickers.is_empty());
    assert!(!root.join("assets").exists());
    editor.locked_tracks.clear();
    fill("第一章", Response::Ok);
    editor.add_title();
    assert_eq!(editor.selected, Some(0));
    let first = editor.project.stickers[0].clone();
    assert_eq!(first.title.as_ref().unwrap().text, "第一章");
    assert_eq!(first.title.as_ref().unwrap().face, Face::Chapter);
    assert_eq!(first.motion.animation, Preset::Pop);
    assert_eq!(first.motion.exit_animation, Some(Preset::None));
    assert_eq!(first.motion.animation_curve, Curve::Smooth);
    fill("放弃", Response::Cancel);
    editor.title_dialog(Some(0));
    assert_eq!(editor.project.stickers[0], first);
    fill("第二章", Response::Ok);
    editor.title_dialog(Some(0));
    assert_eq!(
        editor.project.stickers[0].title.as_ref().unwrap().text,
        "第二章"
    );
    editor.undo();
    assert_eq!(editor.project.stickers[0], first);
    assert!(editor.save());
    let restored = Project::load(&root).unwrap();
    assert_eq!(restored.stickers[0].title, first.title);
    assert_eq!(restored.stickers[0].motion, first.motion);
    drop(editor);
    window.close();
}
