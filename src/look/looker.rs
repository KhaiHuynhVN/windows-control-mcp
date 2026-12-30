use std::collections::HashSet;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use super::helpers::{
    describe_change, describe_content, describe_element, describe_matching_lines,
    describe_missing_window, describe_monitor, describe_surroundings, describe_view,
    describe_window, describe_written_text,
};
use super::models::{EarlierPicture, Include, LookRequest};
use super::scene_capturer::SceneCapturer;
use super::scene_finder::SceneFinder;
use crate::clipboard::{Clipboard, ClipboardContent};
use crate::desktop::Desktop;
use crate::element::{ElementActor, ElementId, ElementInfo, ElementQuery, MainText, UiElement};
use crate::geometry::Area;
use crate::ocr::TextRecognizer;
use crate::report::Report;
use crate::screen::{CursorReader, Detail, Frame, FrameComparer, ImageEncoder, Monitors, Zoom};
use crate::view::{Scene, View};
use crate::window::{WindowController, WindowFinder, WindowInfo};

pub struct Looker;

impl Looker {
    const LONGEST_CONTENT: usize = 20_000;
    const CONTENT_ABOVE_VIEW: usize = 5_000;
    const LONGEST_WAIT_FOR_ANSWER: Duration = Duration::from_secs(3);
    const ANSWER_INTERVAL: Duration = Duration::from_millis(50);
    const VISUAL_PARTS: [Include; 4] = [
        Include::Image,
        Include::Elements,
        Include::Ocr,
        Include::Content,
    ];

    pub fn look(desktop: &mut Desktop, request: &LookRequest) -> Result<Report> {
        let include = request
            .include
            .clone()
            .filter(|include| !include.is_empty())
            .unwrap_or_else(|| vec![Include::Image]);
        let mut report = Report::default();
        if include.contains(&Include::Windows) {
            report.add_text(Self::window_list());
        }
        if include.contains(&Include::Clipboard) {
            Self::add_clipboard(&mut report)?;
        }
        if include.iter().any(|part| Self::VISUAL_PARTS.contains(part)) {
            let scene = SceneFinder::find(desktop, request)?;
            report.append(Self::look_at(desktop, scene, &include, request, None)?);
        }
        Ok(report)
    }

    pub fn picture(
        desktop: &mut Desktop,
        scene: Scene,
        earlier: Option<&EarlierPicture>,
    ) -> Result<Report> {
        Self::look_at(
            desktop,
            scene,
            &[Include::Image],
            &LookRequest::default(),
            earlier,
        )
    }

    fn look_at(
        desktop: &mut Desktop,
        scene: Scene,
        include: &[Include],
        request: &LookRequest,
        earlier: Option<&EarlierPicture>,
    ) -> Result<Report> {
        let needs_pixels = include.contains(&Include::Image) || include.contains(&Include::Ocr);
        let frame = needs_pixels
            .then(|| SceneCapturer::capture(&scene))
            .transpose()?;
        let scene = Scene {
            area: frame.as_ref().map_or(scene.area, |frame| frame.area),
            ..scene
        };
        let image = frame
            .as_ref()
            .filter(|_| include.contains(&Include::Image))
            .map(|frame| ImageEncoder::encode(frame, scene.detail, scene.zoom))
            .transpose()?;
        let (width, height) = image.as_ref().map_or(
            (scene.area.width as u32, scene.area.height as u32),
            |image| (image.width, image.height),
        );
        let view = desktop.views.remember(scene, width, height);

        let mut lines = vec![
            describe_view(&view, image.is_some()),
            describe_surroundings(
                &view,
                WindowFinder::active().as_ref(),
                CursorReader::read().as_ref(),
            ),
        ];
        if needs_pixels {
            lines.extend(
                Self::windows_missing_from(&view.scene)
                    .iter()
                    .map(describe_missing_window),
            );
        }
        lines.extend(
            earlier
                .zip(frame.as_ref())
                .filter(|(earlier, frame)| earlier.frame.area == frame.area)
                .map(|(earlier, frame)| {
                    let change = FrameComparer::compare(&earlier.frame, frame);
                    describe_change(&change, &view, earlier.step_number)
                }),
        );
        if include.contains(&Include::Elements) {
            lines.extend(
                Self::element_lines(desktop, &view, request.find.as_ref())
                    .unwrap_or_else(|error| vec![format!("elements: {error:#}")]),
            );
        }
        if let Some(frame) = frame.filter(|_| include.contains(&Include::Ocr)) {
            lines.extend(
                Self::ocr_lines(&frame, &view, request.find.as_ref())
                    .unwrap_or_else(|error| vec![format!("ocr: {error:#}")]),
            );
        }
        if include.contains(&Include::Content) {
            lines.push(
                Self::content(desktop, &view, request)
                    .unwrap_or_else(|error| format!("content: {error:#}")),
            );
        }

        let mut report = Report::default();
        report.add_text(lines.join("\n"));
        if let Some(image) = image {
            report.add_image(image);
        }
        Ok(report)
    }

    fn windows_missing_from(scene: &Scene) -> Vec<WindowInfo> {
        scene.window.as_ref().map_or_else(
            || WindowFinder::missing_from_picture_of(scene.area),
            |window| {
                let missing = Some(window).filter(|window| window.keeps_out_of_pictures);
                missing.cloned().into_iter().collect()
            },
        )
    }

    fn element_lines(
        desktop: &mut Desktop,
        view: &View,
        find: Option<&String>,
    ) -> Result<Vec<String>> {
        let window = Self::answering_window_behind(view)?;
        let query = ElementQuery {
            find: find.cloned(),
            inside: Some(view.scene.area),
            reaches_out_of_sight: view.scene.is_whole_window,
        };
        let mut listed_ids = HashSet::new();
        let popup_lines = WindowFinder::popups_of(window.id)
            .iter()
            .filter_map(|popup| {
                let title = format!("elements of the popup {}", popup.id);
                Self::listed(desktop, view, popup, &query, &title, &mut listed_ids).ok()
            })
            .collect::<Vec<_>>()
            .concat();
        let is_out_of_reach = !WindowController::accepts_input(&window);
        let hint = is_out_of_reach.then(|| {
            "this app runs as administrator, so its elements stay hidden until act with do=elevate"
                .to_owned()
        });
        let window_lines = Self::listed(
            desktop,
            view,
            &window,
            &query,
            &format!("elements of {window}"),
            &mut listed_ids,
        )?;
        Ok(popup_lines
            .into_iter()
            .chain(window_lines)
            .chain(hint)
            .collect())
    }

    fn listed(
        desktop: &mut Desktop,
        view: &View,
        window: &WindowInfo,
        query: &ElementQuery,
        title: &str,
        listed_ids: &mut HashSet<ElementId>,
    ) -> Result<Vec<String>> {
        let mut listing =
            desktop
                .element_reader
                .list(window.id.handle(), query, &mut desktop.elements)?;
        [&mut listing.elements, &mut listing.out_of_sight]
            .into_iter()
            .for_each(|elements| elements.retain(|element| listed_ids.insert(element.id)));
        let out_of_sight_title = (!listing.out_of_sight.is_empty()).then(|| {
            format!(
                "out of sight, act scrolls to them by id or label ({}):",
                listing.out_of_sight.len()
            )
        });
        let lines_of = |elements: &[ElementInfo]| {
            elements
                .iter()
                .map(|element| describe_element(element, view))
                .collect::<Vec<_>>()
        };
        let omitted = (listing.omitted_count > 0).then(|| {
            format!(
                "{} more elements were left out; narrow the list with find or region",
                listing.omitted_count
            )
        });
        let incomplete = listing.is_incomplete.then(|| {
            "this app answers too slowly to list everything; read the rest from the image or with include=[\"ocr\"], act finds its text by label too"
                .to_owned()
        });
        Ok(
            std::iter::once(format!("{title} ({}):", listing.elements.len()))
                .chain(lines_of(&listing.elements))
                .chain(out_of_sight_title)
                .chain(lines_of(&listing.out_of_sight))
                .chain(omitted)
                .chain(incomplete)
                .collect(),
        )
    }

    fn ocr_lines(frame: &Frame, view: &View, find: Option<&String>) -> Result<Vec<String>> {
        let lines: Vec<String> = match find {
            Some(wanted) => TextRecognizer::find(frame, wanted)?
                .iter()
                .map(|written| describe_written_text(&written.whole_line, written.area, view))
                .collect(),
            None => TextRecognizer::read(frame)?
                .iter()
                .filter_map(|line| Some(describe_written_text(&line.text(), line.area()?, view)))
                .collect(),
        };
        Ok(
            std::iter::once(format!("ocr text ({} lines):", lines.len()))
                .chain(lines)
                .collect(),
        )
    }

    fn content(desktop: &mut Desktop, view: &View, request: &LookRequest) -> Result<String> {
        let requested_element = request.target.as_deref().and_then(ElementId::parse);
        let MainText {
            element,
            text,
            is_still_loading,
        } = match requested_element {
            Some(id) => {
                let element = desktop.elements.get(id)?;
                MainText {
                    text: desktop.element_reader.text_of(&element)?,
                    element,
                    is_still_loading: false,
                }
            }
            None => desktop
                .element_reader
                .main_content(Self::answering_window_behind(view)?.id.handle())?,
        };
        let content = match &request.find {
            Some(wanted) => describe_matching_lines(&text, wanted, Self::LONGEST_CONTENT),
            None => {
                let start = request
                    .start
                    .or_else(|| Self::start_of_part_in_view(&element, &text, view.scene.area));
                describe_content(&text, start, Self::LONGEST_CONTENT)
            }
        };
        Ok(if is_still_loading {
            format!(
                "the browser is still loading the text of this PDF, look again for the rest\n{content}"
            )
        } else {
            content
        })
    }

    fn start_of_part_in_view(element: &UiElement, text: &str, shown_area: Area) -> Option<usize> {
        let latest_start = text
            .chars()
            .count()
            .checked_sub(Self::LONGEST_CONTENT)
            .filter(|&excess| excess > 0)?;
        let position =
            ElementActor::position_in_view(element, text, shown_area).unwrap_or_default();
        Some(
            position
                .saturating_sub(Self::CONTENT_ABOVE_VIEW)
                .min(latest_start),
        )
    }

    fn answering_window_behind(view: &View) -> Result<WindowInfo> {
        let window = Self::window_behind(view)?;
        let started_at = Instant::now();
        while WindowController::is_busy(window.id) {
            ensure!(
                started_at.elapsed() < Self::LONGEST_WAIT_FOR_ANSWER,
                "{window} is busy and does not answer now; use the image, or look again later"
            );
            thread::sleep(Self::ANSWER_INTERVAL);
        }
        Ok(window)
    }

    fn window_behind(view: &View) -> Result<WindowInfo> {
        let center = view.scene.area.center();
        view.scene
            .window
            .clone()
            .or_else(|| {
                (view.scene.zoom == Zoom::EnlargeSmallAreas)
                    .then(|| WindowFinder::at(center))
                    .flatten()
            })
            .or_else(WindowFinder::active)
            .context("no window is there")
    }

    fn window_list() -> String {
        let windows = WindowFinder::list();
        let nameless_front = WindowFinder::active()
            .filter(|front| !windows.iter().any(|window| window.id == front.id));
        std::iter::once("monitors:".to_owned())
            .chain(Monitors::list().iter().map(describe_monitor))
            .chain(["open windows, front to back:".to_owned()])
            .chain(nameless_front.iter().chain(&windows).map(describe_window))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn add_clipboard(report: &mut Report) -> Result<()> {
        match Clipboard::read()? {
            ClipboardContent::Empty => report.add_text("the clipboard is empty"),
            ClipboardContent::Text(text) => report.add_text(format!("clipboard text:\n{text}")),
            ClipboardContent::Files(files) => {
                report.add_text(format!("clipboard files:\n{}", files.join("\n")));
            }
            ClipboardContent::Image(frame) => {
                report.add_text(format!(
                    "clipboard picture, {}x{}",
                    frame.area.width, frame.area.height
                ));
                report.add_image(ImageEncoder::encode(
                    &frame,
                    Detail::Normal,
                    Zoom::ShrinkOnly,
                )?);
            }
        }
        Ok(())
    }
}
