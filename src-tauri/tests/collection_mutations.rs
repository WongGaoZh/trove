use std::fs;

use rust_api_client_lib::collection::{
    MutationError, clone_item, create_collection, create_collection_from_source,
    create_environment, create_folder, create_request, delete_item, load_collection, rename_item,
    save_source_file,
};

fn collection_root(parent: &std::path::Path) -> std::path::PathBuf {
    let root = parent.join("collection");
    fs::create_dir_all(&root).expect("collection root");
    fs::write(
        root.join("opencollection.yml"),
        "opencollection: 1.0.0\ninfo:\n  name: Demo\n",
    )
    .expect("root file");
    root
}

fn new_collection_source(name: &str) -> String {
    format!("opencollection: 1.0.0\ninfo:\n  name: {name}\n")
}

#[test]
fn rejects_names_that_can_escape_the_collection() {
    let error = create_folder(std::path::Path::new("/tmp/collection"), None, "../outside")
        .expect_err("parent traversal must be rejected");
    assert!(matches!(error, MutationError::InvalidName { .. }));
}

#[test]
fn rejects_empty_or_dot_segments_in_parent_paths() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = collection_root(temp.path());
    let error = create_folder(&root, Some("api//v1"), "nested")
        .expect_err("empty path segments must be rejected");
    assert!(matches!(error, MutationError::InvalidPath { .. }));
}

#[test]
fn rejects_absolute_parent_paths_even_when_inside_the_collection() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = collection_root(temp.path());
    let absolute = root.to_string_lossy().to_string();
    let error = create_folder(&root, Some(&absolute), "nested")
        .expect_err("mutation inputs must be collection-relative");
    assert!(matches!(error, MutationError::InvalidPath { .. }));
}

#[test]
fn creates_request_and_folder_inside_collection() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = collection_root(temp.path());
    let root = fs::canonicalize(root).expect("canonical root");

    let folder = create_folder(&root, None, "api").expect("folder");
    assert_eq!(folder.path, root.join("api"));

    let request = create_request(
        &root,
        Some("api"),
        "list",
        "# keep this comment\ninfo:\n  name: List\nhttp:\n  method: GET\n  url: https://example.test\n",
    )
    .expect("request");
    assert_eq!(request.path, root.join("api/list.yml"));
    assert!(request.path.is_file());
    assert!(
        fs::read_to_string(request.path)
            .expect("request source")
            .starts_with("# keep this comment")
    );
}

#[test]
fn clones_and_renames_a_request_without_reformatting_source() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = collection_root(temp.path());
    let root = fs::canonicalize(root).expect("canonical root");
    fs::create_dir_all(root.join("api")).expect("folder");
    let original = root.join("api/list.yaml");
    let source =
        "# preserve\ninfo:\n  name: List\nhttp:\n  method: GET\n  url: https://example.test\n";
    fs::write(&original, source).expect("request");

    let cloned = clone_item(&root, "api/list.yaml", Some("api"), "copy").expect("clone request");
    assert_eq!(cloned.path, root.join("api/copy.yaml"));
    assert_eq!(
        fs::read_to_string(&cloned.path).expect("cloned source"),
        source
    );

    let renamed_source = "# still preserve\ninfo:\n  name: Renamed\nhttp:\n  method: GET\n  url: https://example.test\n";
    let renamed = rename_item(&root, "api/copy.yaml", "renamed", Some(renamed_source))
        .expect("rename request");
    assert_eq!(renamed.path, root.join("api/renamed.yaml"));
    assert_eq!(
        fs::read_to_string(&renamed.path).expect("renamed source"),
        renamed_source
    );
    assert!(!original.with_file_name("copy.yaml").exists());
}

#[test]
fn renames_folder_and_updates_existing_folder_metadata_source() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = collection_root(temp.path());
    fs::create_dir_all(root.join("api")).expect("folder");
    let original = "# preserve\ninfo:\n  name: API\n  type: folder\n";
    fs::write(root.join("api/folder.yml"), original).expect("folder metadata");

    let updated = "# still preserve\ninfo:\n  name: V2\n  type: folder\n";
    let renamed = rename_item(&root, "api", "v2", Some(updated)).expect("rename folder");

    assert_eq!(
        renamed.path,
        fs::canonicalize(root.join("v2")).expect("renamed folder")
    );
    assert_eq!(
        fs::read_to_string(root.join("v2/folder.yml")).expect("metadata"),
        updated
    );
    assert!(!root.join("api").exists());
}

#[test]
fn deleting_an_item_removes_it_from_the_collection_tree() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = collection_root(temp.path());
    let root = fs::canonicalize(root).expect("canonical root");
    fs::create_dir_all(root.join("api")).expect("folder");
    fs::write(
        root.join("api/list.yml"),
        "info:\n  name: List\nhttp:\n  method: GET\n  url: https://example.test\n",
    )
    .expect("request");

    delete_item(&root, "api/list.yml").expect("delete request");
    assert!(!root.join("api/list.yml").exists());
}

#[test]
fn creates_and_saves_environment_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = collection_root(temp.path());
    let root = fs::canonicalize(root).expect("canonical root");
    let source = "name: staging\nvariables:\n  - name: base\n    value: https://example.test\n";

    let environment = create_environment(&root, "staging", source).expect("environment");
    assert_eq!(environment.path, root.join("environments/staging.yml"));
    assert_eq!(
        fs::read_to_string(&environment.path).expect("environment source"),
        source
    );

    let collection = load_collection(&root).expect("load collection");
    assert_eq!(collection.environments.len(), 1);
    assert_eq!(collection.environments[0].name, "staging");
    assert_eq!(collection.environments[0].source, source);

    let updated = "name: staging\nvariables:\n  - name: base\n    value: https://new.test\n";
    let hash = save_source_file(&environment.path, updated, None).expect("save environment");
    assert_eq!(
        fs::read_to_string(&environment.path).expect("updated environment"),
        updated
    );
    save_source_file(&environment.path, updated, Some(&hash)).expect("hash matches");
}

#[test]
fn creates_folder_config_and_collection_root_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = collection_root(temp.path());
    let root = fs::canonicalize(root).expect("canonical root");
    let folder = create_folder(&root, None, "api").expect("folder");
    let folder_file = root.join("api/folder.yml");
    let folder_source = "info:\n  name: API\n  type: folder\nrequest:\n  headers:\n    - name: X-Api\n      value: keep\n";

    assert!(!folder_file.exists());
    let hash = save_source_file(&folder_file, folder_source, None).expect("create folder config");
    assert_eq!(
        fs::read_to_string(&folder_file).expect("folder config"),
        folder_source
    );
    save_source_file(&folder_file, folder_source, Some(&hash)).expect("hash matches");
    assert!(folder.path.is_dir());

    let new_root = create_collection(
        temp.path(),
        "Second",
        "Second",
        "opencollection: 1.0.0\ninfo:\n  name: Second\n",
    )
    .expect("create collection");
    assert!(new_root.path.join("opencollection.yml").is_file());
}

#[test]
fn creates_collection_in_an_existing_empty_directory() {
    let temp = tempfile::tempdir().expect("tempdir");
    let target = temp.path().join("untitled folder");
    fs::create_dir(&target).expect("empty target");

    let result = create_collection(
        temp.path(),
        "Untitled",
        "untitled folder",
        &new_collection_source("Untitled"),
    )
    .expect("reuse empty directory");

    assert_eq!(
        result.path,
        target.canonicalize().expect("canonical target")
    );
    assert!(target.join("opencollection.yml").is_file());
    let loaded = load_collection(&result.path).expect("load collection");
    assert_eq!(loaded.info.name.as_deref(), Some("Untitled"));
}

#[test]
fn reuses_an_empty_directory_that_only_contains_ds_store() {
    let temp = tempfile::tempdir().expect("tempdir");
    let target = temp.path().join("mac folder");
    fs::create_dir(&target).expect("empty target");
    fs::write(target.join(".DS_Store"), "metadata").expect("ds store");

    let result = create_collection(
        temp.path(),
        "Mac Folder",
        "mac folder",
        &new_collection_source("Mac Folder"),
    )
    .expect("ignore ds store");

    assert_eq!(
        result.path,
        target.canonicalize().expect("canonical target")
    );
    assert_eq!(
        fs::read_to_string(target.join(".DS_Store")).expect("ds store kept"),
        "metadata"
    );
    assert!(target.join("opencollection.yml").is_file());
}

#[test]
fn creates_a_unique_sibling_when_the_target_directory_is_not_empty() {
    let temp = tempfile::tempdir().expect("tempdir");
    let target = temp.path().join("collection");
    fs::create_dir(&target).expect("existing target");
    fs::write(target.join("keep.txt"), "keep").expect("existing file");

    let result = create_collection(
        temp.path(),
        "Collection",
        "collection",
        &new_collection_source("Collection"),
    )
    .expect("create unique sibling");

    assert_eq!(
        result.path.file_name().and_then(|name| name.to_str()),
        Some("collection 1")
    );
    assert_eq!(
        fs::read_to_string(target.join("keep.txt")).expect("original kept"),
        "keep"
    );
    assert!(!target.join("opencollection.yml").exists());
    assert!(result.path.join("opencollection.yml").is_file());
}

#[test]
fn skips_existing_unique_suffixes_without_overwriting() {
    let temp = tempfile::tempdir().expect("tempdir");
    for name in ["collection", "collection 1", "collection 2"] {
        let path = temp.path().join(name);
        fs::create_dir(&path).expect("existing candidate");
        fs::write(path.join("keep.txt"), name).expect("existing file");
    }

    let result = create_collection(
        temp.path(),
        "Collection",
        "collection",
        &new_collection_source("Collection"),
    )
    .expect("create next suffix");

    assert_eq!(
        result.path.file_name().and_then(|name| name.to_str()),
        Some("collection 3")
    );
    assert!(result.path.join("opencollection.yml").is_file());
}

#[test]
fn keeps_collection_name_and_folder_name_separate() {
    let temp = tempfile::tempdir().expect("tempdir");
    let target = temp.path().join("folder-name");
    fs::create_dir(&target).expect("empty target");

    let result = create_collection(
        temp.path(),
        "Display Name",
        "folder-name",
        &new_collection_source("Display Name"),
    )
    .expect("create collection");

    assert_eq!(
        result.path,
        target.canonicalize().expect("canonical target")
    );
    let loaded = load_collection(&result.path).expect("load collection");
    assert_eq!(loaded.info.name.as_deref(), Some("Display Name"));
}

#[test]
fn allows_collection_display_names_that_are_not_path_components() {
    let temp = tempfile::tempdir().expect("tempdir");

    let result = create_collection(
        temp.path(),
        "API / v1",
        "api-v1",
        &new_collection_source("API / v1"),
    )
    .expect("display name may contain a slash");

    assert_eq!(
        result.path.file_name().and_then(|name| name.to_str()),
        Some("api-v1")
    );
    let loaded = load_collection(&result.path).expect("load collection");
    assert_eq!(loaded.info.name.as_deref(), Some("API / v1"));
}

#[test]
fn rejects_invalid_folder_names() {
    let temp = tempfile::tempdir().expect("tempdir");

    for name in ["", ".", "..", "a/b", "a\\b"] {
        assert!(matches!(
            create_collection(temp.path(), "Collection", name, "opencollection: 1.0.0\n"),
            Err(MutationError::InvalidName { .. })
        ));
    }
}

#[test]
fn imports_bundled_collection_into_a_new_directory_without_overwriting() {
    let temp = tempfile::tempdir().expect("tempdir");
    let source = r#"
opencollection: 1.0.0
info:
  name: Imported
bundled: true
items:
  - info:
      name: Users
      type: folder
    items:
      - info:
          name: List
          type: http
        http:
          method: GET
          url: https://example.test/users
"#;

    let result = create_collection_from_source(temp.path(), "Imported", source)
        .expect("bundled collection should be materialized");
    assert!(result.path.join("opencollection.yml").is_file());
    assert!(result.path.join("Users/folder.yml").is_file());
    assert!(result.path.join("Users/List.yml").is_file());

    let loaded = load_collection(&result.path).expect("materialized collection should load");
    assert_eq!(loaded.info.name.as_deref(), Some("Imported"));
    assert_eq!(loaded.requests["Users/List"].method.as_deref(), Some("GET"));
    assert!(matches!(
        create_collection_from_source(temp.path(), "Imported", source),
        Err(MutationError::AlreadyExists { .. })
    ));
}
