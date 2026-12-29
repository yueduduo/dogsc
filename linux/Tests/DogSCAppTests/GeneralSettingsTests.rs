use super::{store_library, supports_input, Folder};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[test]
fn capability_flags_separate_input_output_and_aliases() {
    let devices = "Devices:
 D. = Demuxing supported
 DE pulse Pulse Audio
 DE video4linux2,v4l2 Video device
 D x11grab X11 desktop
 E alsa Named pulse device
 D camera not-a-camera";
    assert!(supports_input(devices, "pulse"));
    assert!(supports_input(devices, "v4l2"));
    assert!(supports_input(devices, "video4linux2"));
    assert!(supports_input(devices, "x11grab"));
    assert!(!supports_input(devices, "alsa"));
    assert!(!supports_input(devices, "cam"));
    assert!(!supports_input("", "pulse"));
}

#[test]
fn choosing_the_library_does_not_create_or_move_a_users_assets() {
    let tmp = tempfile::tempdir().unwrap();
    let library = tmp.path().join("现场 图片");
    let config = tmp.path().join("config/asset-folder.json");
    fs::create_dir(&library).unwrap();
    let original = library.join("作品.mov");
    fs::write(&original, b"untouched").unwrap();
    let folder = Folder::Library.resolve(&library).unwrap();
    assert_eq!(folder, Folder::Projects.resolve(&library).unwrap());
    assert!(Folder::Library.resolve(&original).is_err());
    assert!(Folder::Projects.resolve(Path::new("relative-dir")).is_err());
    assert!(Folder::Library.resolve(&library.join("missing")).is_err());
    store_library(&config, Some(&folder)).unwrap();
    let read = || serde_json::from_slice::<Option<PathBuf>>(&fs::read(&config).unwrap()).unwrap();
    assert_eq!(read(), Some(folder));
    store_library(&config, None).unwrap();
    assert_eq!(read(), None);
    assert_eq!(fs::read_dir(library).unwrap().count(), 1);
    assert_eq!(fs::read(original).unwrap(), b"untouched");
}
