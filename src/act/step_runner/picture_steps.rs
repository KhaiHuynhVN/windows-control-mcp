use std::path::{self, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use super::StepRunner;
use crate::act::models::Step;
use crate::act::scene_settler::SceneSettler;
use crate::act::target_resolver::TargetResolver;
use crate::clipboard::Clipboard;
use crate::look::{LookRequest, Looker, SceneCapturer, SceneFinder};
use crate::screen::PictureFile;
use crate::text::with_windows_line_breaks;
use crate::view::Scene;

impl StepRunner<'_> {
    pub(super) fn copy(&self, step: &Step) -> Result<()> {
        match (&step.text, &step.files, &step.picture, step.region) {
            (Some(text), None, None, None) => {
                Clipboard::write_text(&with_windows_line_breaks(text))
            }
            (None, Some(files), None, None) => {
                ensure!(!files.is_empty(), "\"files\" is empty");
                let files = files
                    .iter()
                    .map(|file| Self::existing_file(file))
                    .collect::<Result<Vec<_>>>()?;
                Clipboard::write_files(&files)
            }
            (None, None, Some(picture), None) => {
                Clipboard::write_picture(&PictureFile::read(&Self::existing_file(picture)?)?)
            }
            (None, None, None, Some(_)) => {
                Clipboard::write_picture(&SceneCapturer::capture(&self.scene_to_picture(step)?)?)
            }
            _ => bail!("copy needs one of text, files, picture and region"),
        }
    }

    pub(super) fn take_picture(&mut self, step: &Step) -> Result<()> {
        let scene = self.scene_to_picture(step)?;
        let warning = SceneSettler::let_app_finish(
            self.desktop,
            &scene,
            self.focus.front.working_window(),
            self.pacer,
        );
        if let Some(name) = &step.save_as {
            let file = Self::absolute_path(name)?;
            let picture = SceneCapturer::capture(&scene)?;
            PictureFile::save(&file, &picture)?;
            self.note(format!(
                "saved {}x{} pixels as {}",
                picture.area.width,
                picture.area.height,
                file.display()
            ));
        }
        let picture = Looker::picture(self.desktop, scene, None)?;
        self.note("picture");
        if let Some(warning) = warning {
            self.note(warning);
        }
        self.report.append(picture);
        Ok(())
    }

    fn scene_to_picture(&self, step: &Step) -> Result<Scene> {
        let request = LookRequest {
            target: step.window.clone(),
            region: step.region,
            view: self.focus.view.map(ToOwned::to_owned),
            ..LookRequest::default()
        };
        let is_specific = request.target.is_some() || request.region.is_some();
        if is_specific {
            SceneFinder::find(self.desktop, &request)
        } else {
            TargetResolver::scene_in_focus(self.desktop, self.focus)
        }
    }

    fn existing_file(name: &str) -> Result<PathBuf> {
        let file = Self::absolute_path(name)?;
        ensure!(file.exists(), "there is no file {}", file.display());
        Ok(file)
    }

    fn absolute_path(name: &str) -> Result<PathBuf> {
        path::absolute(Path::new(name)).with_context(|| format!("\"{name}\" is not a path"))
    }
}
