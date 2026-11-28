//! Several items at once: one archive per item, unpacking many archives, converting many.

use archivecraft_engine::model::{CreateOptions, Ctl, ExtractOptions, Format};
use archivecraft_engine::{batch, formats};
use std::fs;
use std::path::{Path, PathBuf};

fn write(path: &Path, text: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    path.to_path_buf()
}

fn zip_opts() -> CreateOptions {
    CreateOptions { format: Format::Zip, ..CreateOptions::default() }
}

#[test]
fn create_each_makes_one_archive_per_item() {
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("in/notes.txt"), "first");
    let b = write(&tmp.path().join("in/photos/one.txt"), "second");
    let b = b.parent().unwrap().to_path_buf();
    let out = tmp.path().join("out");
    fs::create_dir_all(&out).unwrap();

    let reports = batch::create_each(&[a, b], &out, &zip_opts(), &Ctl::new()).unwrap();

    assert_eq!(reports.len(), 2);
    for name in ["notes.zip", "photos.zip"] {
        let archive = out.join(name);
        assert!(archive.is_file(), "{name} was not written");
        let listing = formats::list(&archive, None).unwrap();
        assert!(!listing.entries.is_empty(), "{name} is empty");
    }
}

#[test]
fn extract_many_puts_each_archive_in_its_own_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let a = write(&tmp.path().join("in/a.txt"), "aaa");
    let b = write(&tmp.path().join("in/b.txt"), "bbb");
    let packed = tmp.path().join("packed");
    fs::create_dir_all(&packed).unwrap();
    batch::create_each(&[a, b], &packed, &zip_opts(), &Ctl::new()).unwrap();
    let archives = vec![packed.join("a.zip"), packed.join("b.zip")];
    let dest = tmp.path().join("unpacked");

    let results = batch::extract_many(&archives, &ExtractOptions::to(&dest), true, None, &Ctl::new());

    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|(_, r)| r.is_ok()), "{results:?}");
    assert_eq!(fs::read_to_string(dest.join("a/a.txt")).unwrap(), "aaa");
    assert_eq!(fs::read_to_string(dest.join("b/b.txt")).unwrap(), "bbb");
}

#[test]
fn extract_many_goes_on_after_a_broken_archive() {
    let tmp = tempfile::tempdir().unwrap();
    let good_src = write(&tmp.path().join("in/good.txt"), "fine");
    let packed = tmp.path().join("packed");
    fs::create_dir_all(&packed).unwrap();
    batch::create_each(&[good_src], &packed, &zip_opts(), &Ctl::new()).unwrap();
    let broken = write(&packed.join("broken.zip"), "this is not a zip archive");
    let archives = vec![broken, packed.join("good.zip")];
    let dest = tmp.path().join("unpacked");

    let results = batch::extract_many(&archives, &ExtractOptions::to(&dest), true, None, &Ctl::new());

    assert_eq!(results.len(), 2, "the second archive must still be tried");
    assert!(results[0].1.is_err());
    assert!(results[1].1.is_ok());
    assert_eq!(fs::read_to_string(dest.join("good/good.txt")).unwrap(), "fine");
}

#[test]
fn convert_many_names_targets_after_their_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let src = write(&tmp.path().join("in/report.txt"), "numbers");
    let packed = tmp.path().join("packed");
    fs::create_dir_all(&packed).unwrap();
    batch::create_each(&[src], &packed, &zip_opts(), &Ctl::new()).unwrap();
    let out = tmp.path().join("converted");
    fs::create_dir_all(&out).unwrap();
    let opts = CreateOptions { format: Format::SevenZ, ..CreateOptions::default() };

    let results = batch::convert_many(&[packed.join("report.zip")], &out, &opts, None, false, &Ctl::new());

    assert_eq!(results.len(), 1);
    let (target, result) = &results[0];
    assert_eq!(target, &out.join("report.7z"));
    assert!(result.is_ok(), "{result:?}");
    assert!(target.is_file());
    assert!(packed.join("report.zip").is_file(), "the original stays unless recycling was asked for");
}
