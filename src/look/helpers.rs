use crate::element::{CheckState, ElementInfo};
use crate::geometry::{Area, Point};
use crate::screen::{Cursor, FrameChange, Monitor};
use crate::text::contains_text;
use crate::view::View;
use crate::window::{WindowInfo, WindowState};

pub fn describe_view(view: &View, has_image: bool) -> String {
    let size = format!("{}x{}", view.image_width, view.image_height);
    let image = if has_image {
        format!("image {size}")
    } else {
        format!("no image, positions are pixels of a {size} area")
    };
    format!(
        "{view}: {}, {image}, screen area {}",
        view.scene.title, view.scene.area
    )
}

pub fn describe_surroundings(
    view: &View,
    active_window: Option<&WindowInfo>,
    cursor: Option<&Cursor>,
) -> String {
    let active = active_window.map_or_else(
        || "no active window".to_owned(),
        |window| format!("active window {window}"),
    );
    let pointer = cursor.map_or_else(String::new, |cursor| {
        if view.scene.area.contains(cursor.position) {
            let position = view.point_in_image(cursor.position);
            format!(
                ", cursor at {} ({})",
                describe_point(position),
                cursor.shape
            )
        } else {
            ", cursor outside this view".to_owned()
        }
    });
    format!("{active}{pointer}")
}

pub fn describe_missing_window(window: &WindowInfo) -> String {
    format!(
        "{window} keeps itself out of pictures, so its place looks empty or shows what is behind it; read it with target={} and include=[\"elements\"] or [\"content\"], then point at its labels or ids",
        window.id
    )
}

pub fn describe_change(change: &FrameChange, view: &View, step_number: usize) -> String {
    let Some(area) = change.area else {
        return format!("nothing in this picture has changed since step {step_number}");
    };
    let start = view.point_in_image(Point::new(area.left, area.top));
    let end = view.point_in_image(Point::new(area.right(), area.bottom()));
    format!(
        "since step {step_number}, {} of this picture changed, inside [{}, {}, {}, {}]",
        describe_share(change.changed_pixels, view.scene.area.pixel_count()),
        start.x,
        start.y,
        end.x - start.x,
        end.y - start.y
    )
}

pub fn describe_element(element: &ElementInfo, view: &View) -> String {
    let value = element
        .value
        .as_ref()
        .filter(|value| **value != element.name)
        .map_or_else(String::new, |value| {
            format!(" value=\"{}\"", value.replace(['\r', '\n'], " "))
        });
    let states = [
        (!element.is_enabled).then_some("disabled"),
        element.is_focused.then_some("focused"),
        element.is_password.then_some("password"),
        element.check_state.map(|state| match state {
            CheckState::Checked => "checked",
            CheckState::Unchecked => "unchecked",
            CheckState::Mixed => "partly checked",
        }),
        element
            .is_expanded
            .map(|is_expanded| if is_expanded { "expanded" } else { "collapsed" }),
        element
            .is_selected
            .filter(|&is_selected| is_selected)
            .map(|_| "selected"),
    ];
    let states = states.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let state_text = if states.is_empty() {
        String::new()
    } else {
        format!(" [{states}]")
    };
    let place = if element.is_in_sight() {
        format!(
            " at {}",
            describe_point(view.point_in_image(element.area.center()))
        )
    } else {
        String::new()
    };
    format!(
        "{}{} {element}{value}{place}{state_text}",
        "  ".repeat(element.depth),
        element.id,
    )
}

pub fn describe_written_text(text: &str, area: Area, view: &View) -> String {
    format!(
        "\"{text}\" at {}",
        describe_point(view.point_in_image(area.center()))
    )
}

pub fn describe_content(text: &str, start: Option<usize>, longest: usize) -> String {
    let Some(first) = start else {
        return format!("content:\n{text}");
    };
    let length = text.chars().count();
    let part: String = text.chars().skip(first).take(longest).collect();
    let end = first + part.chars().count();
    format!("content, characters {first} to {end} of {length}; start reads another part:\n{part}")
}

pub fn describe_matching_lines(text: &str, wanted: &str, longest: usize) -> String {
    let matching_lines: Vec<(usize, &str)> = text
        .split('\n')
        .scan(0, |next_start, line| {
            let start = *next_start;
            *next_start += line.chars().count() + 1;
            Some((start, line))
        })
        .filter(|(_, line)| contains_text(line, wanted))
        .collect();
    let mut remaining = longest;
    let shown: Vec<String> = matching_lines
        .iter()
        .map(|(start, line)| format!("{start}: {line}"))
        .take_while(|line| {
            let fits = line.chars().count() <= remaining;
            remaining = remaining.saturating_sub(line.chars().count());
            fits
        })
        .collect();
    let omitted_count = matching_lines.len() - shown.len();
    let omitted = (omitted_count > 0).then(|| format!("{omitted_count} more lines were left out"));
    std::iter::once(format!(
        "content lines with \"{wanted}\", each after the position it starts at ({}):",
        matching_lines.len()
    ))
    .chain(shown)
    .chain(omitted)
    .collect::<Vec<_>>()
    .join("\n")
}

pub fn describe_window(window: &WindowInfo) -> String {
    let notes = [
        window.is_active.then_some("active"),
        match window.state {
            WindowState::Normal => None,
            WindowState::Minimized => Some("minimized"),
            WindowState::Maximized => Some("maximized"),
        },
        window
            .process
            .runs_as_administrator
            .then_some("runs as administrator"),
        window.is_not_responding.then_some("not responding"),
        window
            .is_on_another_desktop
            .then_some("on another virtual desktop, activate goes there"),
        window
            .keeps_out_of_pictures
            .then_some("keeps itself out of pictures"),
    ];
    std::iter::once(format!("{window}"))
        .chain((window.state != WindowState::Minimized).then(|| format!("at {}", window.area)))
        .chain(notes.into_iter().flatten().map(ToOwned::to_owned))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn describe_monitor(monitor: &Monitor) -> String {
    let primary = if monitor.is_primary { ", primary" } else { "" };
    format!(
        "monitor:{} at {}, scale {}%{primary}",
        monitor.index, monitor.area, monitor.scale_percent
    )
}

fn describe_share(part: u64, whole: u64) -> String {
    let percent = 100.0 * part as f64 / whole as f64;
    match percent {
        1.0.. => format!("{percent:.0}%"),
        0.1.. => format!("{percent:.1}%"),
        _ => "under 0.1%".to_owned(),
    }
}

fn describe_point(point: Point) -> String {
    format!("{},{}", point.x, point.y)
}
