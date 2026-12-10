use std::fs;
use std::path::{Path, PathBuf};

use rust_api_client_lib::postman_native::{
    list_postman_native_git_collections, looks_like_postman_native_workspace,
    read_postman_native_git_source,
};

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("project root")
        .join("fixtures/postman-native-v3")
}

fn copy_fixture(source_root: &Path, target_root: &Path) {
    for relative in [
        "collection/.resources/definition.yaml",
        "collection/CM/.resources/definition.yaml",
        "collection/CM/测试请求.request.yaml",
        "environments/02-dev.environment.yaml",
    ] {
        let source = source_root.join(relative);
        let target_relative =
            if let Some(collection_relative) = relative.strip_prefix("collection/") {
                Path::new("collections/porsche-1").join(collection_relative)
            } else {
                PathBuf::from(relative)
            };
        let target = target_root.join(target_relative);
        fs::create_dir_all(target.parent().expect("fixture parent")).expect("create fixture dir");
        fs::copy(source, target).expect("copy sanitized fixture");
    }
}

fn add_collection(workspace: &Path, name: &str) {
    let collection = workspace.join("collections").join(name);
    fs::create_dir_all(collection.join(".resources")).expect("collection resources");
    fs::write(
        collection.join(".resources/definition.yaml"),
        format!("$kind: collection\nname: {name}\n"),
    )
    .expect("collection definition");
}

#[test]
fn postman_native_reads_only_yaml_sources_and_adjacent_environments_in_sorted_order() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source_root = fixture_root();
    let workspace = temp.path().join("postman");
    copy_fixture(&source_root, &workspace);
    let collection = workspace.join("collections/porsche-1");
    fs::create_dir_all(collection.join(".git")).expect("git metadata dir");
    fs::write(collection.join(".git/ignored.request.yaml"), "ignored").expect("git metadata");
    fs::create_dir_all(collection.join(".hidden")).expect("hidden dir");
    fs::write(collection.join(".hidden/ignored.request.yaml"), "ignored").expect("hidden source");
    fs::create_dir_all(collection.join("CM/.resources/examples")).expect("examples dir");
    fs::write(
        collection.join("CM/.resources/examples/ignored.request.yaml"),
        "ignored",
    )
    .expect("example source");
    fs::write(collection.join("metadata.yaml"), "ignored").expect("metadata");
    fs::write(collection.join("README.md"), "ignored").expect("readme");

    let view = read_postman_native_git_source(&collection).expect("read native source");

    let paths: Vec<&str> = view
        .files
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![
            ".resources/definition.yaml",
            "CM/.resources/definition.yaml",
            "CM/测试请求.request.yaml",
        ]
    );
    assert!(view.files[0].source.starts_with("$kind: collection"));
    let environment_paths: Vec<&str> = view
        .environments
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect();
    assert_eq!(environment_paths, vec!["02-dev.environment.yaml"]);
}

#[test]
fn postman_native_lists_collections_from_workspace_and_parent_directories() {
    let temp = tempfile::tempdir().expect("tempdir");
    let workspace = temp.path().join("postman");
    copy_fixture(&fixture_root(), &workspace);
    add_collection(&workspace, "porsche-2");

    for selected in [
        temp.path().to_path_buf(),
        workspace.clone(),
        workspace.join("collections"),
    ] {
        let collections =
            list_postman_native_git_collections(&selected).expect("list workspace collections");
        let names: Vec<&str> = collections
            .iter()
            .map(|collection| collection.name.as_str())
            .collect();
        assert_eq!(names, vec!["Trove Native API", "porsche-2"]);
        assert!(
            collections
                .iter()
                .all(|collection| Path::new(&collection.path).is_absolute())
        );
    }
}

#[test]
fn postman_native_manifest_preserves_top_level_order_and_ignores_nested_definitions() {
    let temp = tempfile::tempdir().expect("tempdir");
    let workspace = temp.path().join("postman");
    fs::create_dir_all(workspace.join(".postman")).expect("postman metadata");
    add_collection(&workspace, "first");
    add_collection(&workspace, "second");
    add_collection(&workspace, "first/nested");
    fs::write(
        workspace.join(".postman/resources.yaml"),
        "localResources:\n  collections:\n    - ../collections/second\n    - ../collections/first\nworkspace:\n  id: test\n",
    )
    .expect("resources manifest");

    let collections =
        list_postman_native_git_collections(&workspace).expect("list manifest collections");

    assert_eq!(
        collections
            .iter()
            .map(|collection| collection.name.as_str())
            .collect::<Vec<_>>(),
        vec!["second", "first"]
    );
    assert_eq!(collections.len(), 2);
}

#[test]
fn postman_native_missing_manifest_is_detected_without_writing_source() {
    let temp = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(temp.path().join(".postman")).expect("postman metadata");

    assert!(looks_like_postman_native_workspace(temp.path()));
    assert!(!temp.path().join("workspace.yml").exists());
}

#[test]
fn postman_native_detection_ignores_trove_workspace_under_unrelated_postman_parent() {
    let temp = tempfile::tempdir().expect("tempdir");
    let parent = temp.path().join("porsche-work");
    let workspace = parent.join("bruno-porsche");
    fs::create_dir_all(parent.join(".postman")).expect("unrelated postman metadata");
    fs::write(parent.join(".postman/config.json"), "{}").expect("postman config");
    fs::create_dir_all(&workspace).expect("workspace root");
    fs::write(
        workspace.join("workspace.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: bruno-porsche\n  type: workspace\ncollections: []\n",
    )
    .expect("workspace manifest");

    assert!(!looks_like_postman_native_workspace(&workspace));
}

#[test]
fn postman_native_lists_the_selected_collection_itself() {
    let temp = tempfile::tempdir().expect("tempdir");
    let workspace = temp.path().join("postman");
    copy_fixture(&fixture_root(), &workspace);
    let selected = workspace.join("collections/porsche-1");

    let collections =
        list_postman_native_git_collections(&selected).expect("list selected collection");

    assert_eq!(collections.len(), 1);
    assert_eq!(collections[0].name, "Trove Native API");
    assert_eq!(
        Path::new(&collections[0].path),
        selected.canonicalize().expect("canonical collection")
    );
}

#[test]
fn postman_native_collection_list_ignores_children_without_a_definition() {
    let temp = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(temp.path().join("collections/not-a-collection"))
        .expect("non-collection dir");
    fs::write(temp.path().join("collections/README.md"), "ignored").expect("readme");

    let collections = list_postman_native_git_collections(temp.path().join("collections"))
        .expect("list empty collections");

    assert!(collections.is_empty());
}

#[cfg(unix)]
#[test]
fn postman_native_collection_list_ignores_symlinked_collections() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().expect("tempdir");
    let collections = temp.path().join("collections");
    let outside = temp.path().join("outside");
    fs::create_dir_all(outside.join(".resources")).expect("outside resources");
    fs::write(
        outside.join(".resources/definition.yaml"),
        "$kind: collection\nname: Outside\n",
    )
    .expect("outside definition");
    fs::create_dir_all(&collections).expect("collections dir");
    symlink(&outside, collections.join("outside")).expect("collection symlink");

    let listed = list_postman_native_git_collections(&collections).expect("list collections");

    assert!(listed.is_empty());
}

#[test]
fn postman_native_rejects_directories_without_a_root_definition() {
    let temp = tempfile::tempdir().expect("tempdir");

    let result = read_postman_native_git_source(temp.path());

    assert!(result.is_err());
}

#[test]
fn postman_native_prefers_workspace_environments_when_collection_is_named_environments() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source_root = fixture_root();
    let workspace = temp.path().join("postman");
    copy_fixture(&source_root, &workspace);

    let selected = workspace.join("collections/environments");
    fs::create_dir_all(selected.join(".resources")).expect("collection resources");
    fs::copy(
        workspace.join("collections/porsche-1/.resources/definition.yaml"),
        selected.join(".resources/definition.yaml"),
    )
    .expect("copy collection definition");

    let view = read_postman_native_git_source(&selected).expect("read named collection");

    let environment_paths: Vec<&str> = view
        .environments
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect();
    assert_eq!(environment_paths, vec!["02-dev.environment.yaml"]);
}

#[test]
fn postman_native_does_not_use_collection_named_environments_as_workspace_environment_dir() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source_root = fixture_root();
    let workspace = temp.path().join("postman");
    copy_fixture(&source_root, &workspace);
    fs::remove_dir_all(workspace.join("environments")).expect("remove workspace environments");

    let selected = workspace.join("collections/foo");
    fs::create_dir_all(selected.join(".resources")).expect("collection resources");
    fs::copy(
        workspace.join("collections/porsche-1/.resources/definition.yaml"),
        selected.join(".resources/definition.yaml"),
    )
    .expect("copy collection definition");
    fs::create_dir_all(workspace.join("collections/environments")).expect("named collection");
    fs::copy(
        source_root.join("environments/02-dev.environment.yaml"),
        workspace.join("collections/environments/02-dev.environment.yaml"),
    )
    .expect("copy named collection file");

    let view = read_postman_native_git_source(&selected).expect("read collection");

    assert!(view.environments.is_empty());
}

#[cfg(unix)]
#[test]
fn postman_native_rejects_source_symlinks_outside_the_selected_collection() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().expect("tempdir");
    let collection = temp.path().join("collection");
    let outside = temp.path().join("outside.request.yaml");
    fs::create_dir_all(collection.join(".resources")).expect("resources dir");
    fs::write(
        collection.join(".resources/definition.yaml"),
        "$kind: collection\nname: Safe\n",
    )
    .expect("root definition");
    fs::write(&outside, "secret: must-not-be-read-or-printed\n").expect("outside source");
    symlink(&outside, collection.join("outside.request.yaml")).expect("source symlink");

    let result = read_postman_native_git_source(&collection);

    assert!(result.is_err());
}
