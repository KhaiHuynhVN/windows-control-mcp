use super::models::RingToAnswer;
use crate::desktop::Desktop;
use crate::element::Passage;
use crate::look::describe_view;
use crate::report::Report;

pub struct RingTeller;

impl RingTeller {
    const NO_TEXT: &'static str =
        "the app does not tell what is written there, so read it from the image";
    const NO_TEXT_BETWEEN_OTHERS: &'static str = "they point at an empty place, or the app does not tell what is written there, so look at the image";
    const WHAT_TO_DO_NOW: &'static str = "now, in one message, first answer with show_text, then call watch with mode=ring again; if there is nothing to answer, call show_text without text, because the screen says that you are looking";

    pub fn tell(desktop: &mut Desktop, call: &RingToAnswer) -> Report {
        let RingToAnswer {
            ring,
            seconds_ago,
            skipped_rings,
        } = call;
        let view = desktop
            .views
            .remember(ring.scene.clone(), ring.image.width, ring.image.height);
        let place = view.point_in_image(ring.place);
        let window = ring
            .window
            .as_ref()
            .map_or_else(String::new, |window| format!(", in {window}"));
        let skipped = (*skipped_rings > 0).then(|| {
            format!("rings before that one which came while you were busy: {skipped_rings}")
        });
        let passage = ring
            .passage
            .as_ref()
            .map_or_else(|| Self::NO_TEXT.to_owned(), Self::describe_passage);
        let lines: Vec<String> = [format!(
            "the user rang {seconds_ago:.1}s ago, pointing at {},{} of the image{window}",
            place.x, place.y
        )]
        .into_iter()
        .chain(skipped)
        .chain([
            describe_view(&view, true),
            passage,
            Self::WHAT_TO_DO_NOW.to_owned(),
        ])
        .collect();
        let mut report = Report::default();
        report.add_text(lines.join("\n"));
        report.add_image(ring.image.clone());
        report
    }

    fn describe_passage(passage: &Passage) -> String {
        let pointed_at = if passage.pointed_at.is_empty() {
            Self::NO_TEXT_BETWEEN_OTHERS.to_owned()
        } else {
            format!("what they point at:\n{}", passage.pointed_at.join("\n"))
        };
        [
            Some(pointed_at),
            Self::describe_neighbors("above it", &passage.above),
            Self::describe_neighbors("below it", &passage.below),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
    }

    fn describe_neighbors(side: &str, lines: &[String]) -> Option<String> {
        (!lines.is_empty()).then(|| format!("{side}:\n{}", lines.join("\n")))
    }
}
