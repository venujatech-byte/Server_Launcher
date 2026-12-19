//! Prefer the desktop's XDG file chooser, retaining GTK when portals are absent.
#[cfg(not(target_os = "linux"))]
pub(crate) use rfd::FileDialog;

#[cfg(target_os = "linux")]
mod linux {
    use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
    use std::path::PathBuf;

    #[derive(Default)]
    pub(crate) struct FileDialog {
        title: Option<String>,
        name: Option<String>,
        filters: Vec<(String, Vec<String>)>,
    }

    #[derive(Clone, Copy)]
    enum Choice { File, Files, Folder, Save }

    impl FileDialog {
        pub(crate) fn new() -> Self { Self::default() }

        pub(crate) fn set_title(mut self, title: impl Into<String>) -> Self {
            self.title = Some(title.into());
            self
        }

        pub(crate) fn set_file_name(mut self, name: impl Into<String>) -> Self {
            self.name = Some(name.into());
            self
        }

        pub(crate) fn add_filter(mut self, name: impl Into<String>, extensions: &[impl AsRef<str>]) -> Self {
            self.filters.push((name.into(), extensions.iter().map(|ext| ext.as_ref().to_owned()).collect()));
            self
        }

        pub(crate) fn pick_file(self) -> Option<PathBuf> { self.choose(Choice::File)?.into_iter().next() }
        pub(crate) fn pick_files(self) -> Option<Vec<PathBuf>> { self.choose(Choice::Files) }
        pub(crate) fn pick_folder(self) -> Option<PathBuf> { self.choose(Choice::Folder)?.into_iter().next() }
        pub(crate) fn save_file(self) -> Option<PathBuf> { self.choose(Choice::Save)?.into_iter().next() }

        fn choose(self, choice: Choice) -> Option<Vec<PathBuf>> {
            let mut fallback = rfd::FileDialog::new();
            if let Some(title) = &self.title { fallback = fallback.set_title(title); }
            if let Some(name) = &self.name { fallback = fallback.set_file_name(name); }
            for (name, extensions) in &self.filters {
                fallback = fallback.add_filter(name, extensions);
            }
            // A Tauri command can already be inside a Tokio runtime.
            let portal = std::thread::spawn(move || {
                // ashpd retains its DBus connection across requests, so its
                // executor must outlive any single chooser.
                static RUNTIME: std::sync::OnceLock<Result<tokio::runtime::Runtime, String>> = std::sync::OnceLock::new();
                let runtime = RUNTIME.get_or_init(|| tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1).enable_all().build().map_err(|error| error.to_string()))
                    .as_ref().map_err(|error| std::io::Error::other(error.clone()))?;
                runtime.block_on(async move {
                    let filters = self.filters.iter().map(|(name, extensions)| {
                        extensions.iter().fold(FileFilter::new(name), |filter, ext| filter.glob(&format!("*.{ext}")))
                    });
                    let request = match choice {
                        Choice::Save => SelectedFiles::save_file().title(self.title.as_deref())
                            .current_name(self.name.as_deref()).filters(filters).modal(true).send().await,
                        _ => SelectedFiles::open_file().title(self.title.as_deref())
                            .multiple(matches!(choice, Choice::Files)).directory(matches!(choice, Choice::Folder))
                            .filters(filters).modal(true).send().await,
                    };
                    match request {
                        Ok(request) => match request.response() {
                            Ok(files) => Ok(Some(files.uris().iter().filter_map(|uri| uri.to_file_path().ok()).collect())),
                            Err(ashpd::Error::Response(_)) => Ok(None),
                            Err(error) => Err(std::io::Error::other(error)),
                        },
                        Err(ashpd::Error::Response(_)) => Ok(None),
                        Err(error) => Err(std::io::Error::other(error)),
                    }
                })
            }).join();
            match portal {
                Ok(Ok(paths)) => paths,
                _ => match choice {
                    Choice::File => fallback.pick_file().map(|path| vec![path]),
                    Choice::Files => fallback.pick_files(),
                    Choice::Folder => fallback.pick_folder().map(|path| vec![path]),
                    Choice::Save => fallback.save_file().map(|path| vec![path]),
                },
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) use linux::FileDialog;
