//! Regression tests for project prefill and console ownership.

use super::*;

#[test]
fn review_prefills_the_owner_machine_and_saved_folder() {
    let logs = Arc::new(Mutex::new(VecDeque::new()));
    let local = ProjectReview::new("local".into(), ".".into(), Arc::downgrade(&logs));
    assert!(Path::new(&local.directory).is_absolute());
    assert_eq!(local.target, local.source);

    let remote = SshProject::new("~/workspace/my app".into(), "redis-server", 6379);
    let mut review = ProjectReview::new(
        "saved-ssh".into(),
        remote.directory.clone(),
        Arc::downgrade(&remote.logs),
    );
    assert_eq!(review.directory, "~/workspace/my app");
    assert_eq!(review.source, "saved-ssh");
    assert_eq!(review.target, "saved-ssh");
    assert!(review.detecting.is_none());
    assert!(review.last_build.is_none());
    assert!(!Arc::ptr_eq(&review.console.upgrade().unwrap(), &logs));

    drop(remote);
    assert!(!review.render(&Context::default(), &[], &mut DockerPage::default()));
}

#[test]
fn server_launch_keeps_only_recognized_commands_and_ports() {
    let local = ProjectReview::for_server(".".into(), Default::default(), "npm run dev", 4321);
    assert_eq!(local.launch.preset, Some("npm run dev"));
    assert_eq!(local.launch.port, 4321);
    assert_eq!(dockerize::Launch::new("redis-server --requirepass example", 6379).preset, None);
}

#[test]
fn custom_runtime_requires_explicit_image_and_command() {
    let mut review = ProjectReview::for_server(".".into(), Default::default(), "run --token private", 9000);
    review.apply_detection(dockerize::detect(|_| Ok(false), |_, _| Ok(None)).unwrap());
    review.profile = Some(Profile::custom());
    review.custom_base = "python:3.12-slim".into();
    review.startup = "[]".into();
    assert!(review.recipe().is_err());
    review.startup = r#"["python","app.py"]"#.into();
    let file = review.recipe().unwrap().dockerfile;
    assert!(file.contains("EXPOSE 9000\nCMD [\"python\",\"app.py\"]"));
    assert!(!file.contains("private"));
    review.custom_base.push_str("\nRUN echo bad");
    assert!(review.recipe().is_err());
}

#[test]
fn packaged_service_needs_no_project_or_host_files() {
    let mut review = ProjectReview::for_server(String::new(), Default::default(), "redis-server", 6379);
    review.detect(&Context::default(), &[]).unwrap();
    assert_eq!(review.image, "redis:dev");
    assert_eq!(review.recipe().unwrap().ignore, "**\n");
    assert!(review.detecting.is_none());
    let dir = tempfile::tempdir().unwrap();
    review.prepare_save(dir.path(), review.recipe().unwrap()).unwrap();
    assert!(matches!(review.save[1].asset, Asset::RecipeIgnore));
}

#[test]
fn server_review_routes_redis_and_flask_through_the_build_recipe() {
    for (command, port, expected) in [
        ("redis-server", 6380, "FROM redis:"),
        ("flask run --port 5000 --debug", 5050, "FROM python:"),
    ] {
        let mut review = ProjectReview::for_server(".".into(), Default::default(), command, port);
        review.apply_detection(dockerize::detect(|_| Ok(false), |_, _| Ok(None)).unwrap());
        review.compose = true;
        let recipe = review.recipe().unwrap();
        assert!(recipe.dockerfile.starts_with(expected));
        let internal = if port == 6380 { 6379 } else { port };
        assert!(recipe.compose.unwrap().contains(&format!("127.0.0.1:8080:{internal}")));
        assert!(!review.production);
        assert!(!recipe.dockerfile.contains("--debug"));
    }
}

#[test]
fn saving_reviewed_files_keeps_the_build_review_current() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("requirements.txt"), "flask").unwrap();
    let mut review = ProjectReview::new("local".into(), root.display().to_string(), Default::default());
    review.apply_detection(dockerize::detect_local(root).unwrap());
    review.compose = true;
    review.prepare_save(root, review.recipe().unwrap()).unwrap();
    for file in &mut review.save {
        let FileReview::Local(write) = &file.review else { unreachable!() };
        write.apply(false).unwrap();
        file.mark_saved(review.facts.as_mut());
        assert_eq!(review.facts.as_ref(), Some(&dockerize::detect_local(root).unwrap()));
    }
    std::fs::write(root.join("requirements.txt"), "django").unwrap();
    assert_ne!(review.facts.as_ref(), Some(&dockerize::detect_local(root).unwrap()));
}

#[test]
fn a_build_plan_can_only_be_submitted_once() {
    let mut review = ProjectReview::new("local".into(), ".".into(), Default::default());
    let facts = dockerize::detect(|_| Ok(false), |_, _| Ok(None)).unwrap();
    let engine = Engine::Local(crate::docker::EngineTarget::endpoint("unix:///fixture").unwrap());
    let recipe = Recipe { dockerfile: "FROM scratch".into(), ignore: String::new(), compose: None, warning: None };
    review.plan = Some(BuildPlan {
        engine, service_root: None,
        context: ReviewedContext::SshFolder(Arc::new(builds::RemoteRecipe { recipe, facts })),
    });
    review.preview = Some(Preview::Steps);
    assert!(review.take_build_plan().is_some());
    assert!(review.preview.is_none() && review.take_build_plan().is_none());
}

#[test]
fn public_access_does_not_follow_a_changed_machine() {
    let mut review = ProjectReview::for_server(".".into(), Default::default(), "npm run dev", 4321);
    review.exposed = true;
    review.invalidate_for_host_change(&[]);
    assert!(review.exposed);
    review.target_binding = Some("old-target".into());
    review.invalidate_for_host_change(&[]);
    assert!(!review.exposed);
    review.exposed = true;
    review.source_binding = Some("old-source".into());
    review.invalidate_for_host_change(&[]);
    assert!(!review.exposed);
}

#[test]
fn saved_vite_server_produces_a_filtered_upload_without_editing_the_project() {
    use std::fs;
    let root = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("package.json", r#"{"name":"demo","scripts":{"dev":"vite","build":"vite build"},"devDependencies":{"vite":"7"}}"#),
        ("package-lock.json", r#"{"lockfileVersion":3}"#),
        ("index.html", "<title>fixture</title>"),
        ("Dockerfile", "FROM scratch"),
        (".dockerignore", "private.txt\n"),
        ("private.txt", "excluded"),
        (".env", "dummy"),
    ] {
        fs::write(root.path().join(name), text).unwrap();
    }
    let mut review = ProjectReview::for_server(
        root.path().display().to_string(), Default::default(), "npm run dev", 4321,
    );
    review.apply_detection(dockerize::detect_local(root.path()).unwrap());
    review.compose = true;
    let recipe = review.recipe().unwrap();
    assert!(recipe.dockerfile.contains("RUN npm ci"));
    assert!(recipe.dockerfile.contains(r#""--port","4321","--strictPort""#));
    assert!(recipe.compose.as_ref().unwrap().contains("127.0.0.1:8080:4321"));
    let upload = Manifest::review_recipe(root.path(), &recipe, &AtomicBool::new(false)).unwrap();
    assert_eq!(upload.files, [
        "Dockerfile", "Dockerfile.dockerignore", "index.html", "package-lock.json", "package.json",
    ]);
    assert_eq!(upload.preview, recipe.dockerfile);
    assert_eq!(fs::read_to_string(root.path().join("Dockerfile")).unwrap(), "FROM scratch");
    assert!(!root.path().join("compose.yaml").exists());
}
