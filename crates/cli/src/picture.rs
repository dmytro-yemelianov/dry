//! The picture of a complete file: every move that the machine state read from it, from above and from the side.
//!
//! It is drawn from the moves and from nothing else, so it shows what the written file does, not what the toolpath
//! meant. Its text is numbers and fixed words, and the same moves give the same bytes.

use dry_core::complete::{FileMove, FileTurn};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt::Write;

/// The most that one chord of an arc spans.
const CHORD: f64 = TAU / 72.0;
/// Each view is half of the picture, and its drawing fits in this many pixels across and down.
const ROOM: [f64; 2] = [540.0, 1040.0];
const MIDDLE: f64 = 600.0;
/// Says who drew the picture, so that the next one may replace it.
const MARK: &str = "<!-- drawn by dry compile -->";

/// Whether a file is one of these pictures.
#[must_use]
pub fn is_picture(file: &[u8]) -> bool {
    String::from_utf8_lossy(file).contains(MARK)
}

/// The picture as SVG. The moves of lines outside `design_lines` are those of the start and end sequences.
#[must_use]
pub fn picture_svg(moves: &[FileMove], design_lines: (usize, usize)) -> String {
    let (first, last) = design_lines;
    let mut paths = Vec::new();
    for one in moves {
        let Some(points) = points(one) else {
            continue;
        };
        let pushes = one.filament.is_some_and(|filament| filament > 0.0);
        let prints = pushes && (one.turn.is_some() || one.start != one.end);
        let class = match ((first..=last).contains(&one.line), prints) {
            (true, true) => "print",
            (true, false) => "travel",
            (false, true) => "sequence",
            (false, false) => "sequence dashed",
        };
        paths.push((class, points));
    }
    let not_drawn = moves.len() - paths.len();

    // Of all that is drawn, which the views have to hold, and of what prints, which they state.
    let all = extents(paths.iter().flat_map(|(_, points)| points));
    let printed = paths.iter().filter(|(class, _)| *class == "print");
    let printed = extents(printed.flat_map(|(_, points)| points));
    // One scale for both views, so that they compare. Room for the scale bar even around a single point.
    let size = |axis: usize| all.map_or(0.0, |all| all[axis][1] - all[axis][0]).max(12.0);
    let scale = (ROOM[0] / size(0))
        .min(ROOM[1] / size(1))
        .min(ROOM[1] / size(2));

    let mut svg = String::new();
    // Writing to a `String` does not fail.
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1200\" height=\"1200\" viewBox=\"0 0 1200 1200\">\n\
         {MARK}\n\
         <style>\n\
         polyline, line {{ fill: none; }}\n\
         .print {{ stroke: #1f4e9c; }}\n\
         .travel {{ stroke: #8c8c8c; stroke-dasharray: {dash:.4} {dash:.4}; }}\n\
         .sequence {{ stroke: #d0661c; }}\n\
         .dashed {{ stroke-dasharray: {dash:.4} {dash:.4}; }}\n\
         .rule {{ stroke: #ccc; }}\n\
         .bar {{ stroke: #000; }}\n\
         text {{ font: 16px sans-serif; }}\n\
         </style>\n\
         <rect width=\"1200\" height=\"1200\" fill=\"#fff\"/>\n\
         <line class=\"rule\" x1=\"600\" y1=\"0\" x2=\"600\" y2=\"1200\"/>\n\
         <text x=\"30\" y=\"1190\">moves not drawn, where an end or a centre is unknown: {not_drawn}</text>",
        dash = 4.0 / scale,
    );
    let views = [
        ("above", "from above (X, Y)", 1, "Y", 0.0),
        ("side", "from the side (X, Z)", 2, "Z", MIDDLE),
    ];
    for (id, title, up, name, left) in views {
        let _ = writeln!(svg, "<text x=\"{}\" y=\"30\">{title}</text>", left + 30.0);
        if let Some(printed) = printed {
            let ([x, x_to], [v, v_to]) = (printed[0], printed[up]);
            let _ = writeln!(
                svg,
                "<text x=\"{}\" y=\"1140\">prints X {x:.2} to {x_to:.2}, {name} {v:.2} to {v_to:.2} mm</text>",
                left + 30.0
            );
        }
        let _ = writeln!(
            svg,
            "<text x=\"{:.2}\" y=\"1165\">10 mm</text>",
            left + 40.0 + 10.0 * scale
        );
        // The middle of what is drawn goes to the middle of the view, and up in mm is up in the picture.
        let middle = |axis: usize| all.map_or(0.0, |all| (all[axis][0] + all[axis][1]) / 2.0);
        let across = left + MIDDLE / 2.0 - scale * middle(0);
        let down = MIDDLE - 20.0 + scale * middle(up);
        let _ = writeln!(
            svg,
            "<g id=\"{id}\" transform=\"translate({across:.4} {down:.4}) scale({scale:.6} {:.6})\" stroke-width=\"{:.4}\">",
            -scale,
            1.2 / scale
        );
        for (class, points) in &paths {
            let _ = write!(svg, "<polyline class=\"{class}\"");
            if *class == "print" {
                svg.push_str(" stroke-opacity=\"0.5\"");
            }
            svg.push_str(" points=\"");
            for (n, point) in points.iter().enumerate() {
                let space = if n == 0 { "" } else { " " };
                let _ = write!(svg, "{space}{:.2},{:.2}", point[0], point[up]);
            }
            svg.push_str("\"/>\n");
        }
        // The bar is 10 mm of the view, 30 pixels in from its left and 40 up from the bottom of the picture.
        let (bar, height) = (
            middle(0) + (30.0 - MIDDLE / 2.0) / scale,
            middle(up) - (1160.0 - (MIDDLE - 20.0)) / scale,
        );
        let _ = writeln!(
            svg,
            "<line class=\"bar\" x1=\"{bar:.2}\" y1=\"{height:.2}\" x2=\"{:.2}\" y2=\"{height:.2}\"/>\n</g>",
            bar + 10.0
        );
    }
    svg.push_str("</svg>\n");
    svg
}

/// Where the head goes in one move, X, Y and Z in mm: both ends, and of an arc the chords between them. `None` if the
/// machine state does not know an end or the centre.
fn points(one: &FileMove) -> Option<Vec<[f64; 3]>> {
    let known = |[x, y, z]: [Option<f64>; 3]| Some([x?, y?, z?]);
    let (start, end) = (known(one.start)?, known(one.end)?);
    let Some(FileTurn {
        clockwise,
        to_centre: [Some(i), Some(j)],
    }) = one.turn
    else {
        // A straight move, or an arc about a centre that is not known.
        return one.turn.is_none().then(|| vec![start, end]);
    };
    let centre = [start[0] + i, start[1] + j];
    let from = libm::atan2(-j, -i);
    let way = if clockwise { -1.0 } else { 1.0 };
    let turned = |to: f64| (way * (to - from)).rem_euclid(TAU);
    // An arc that ends where it starts is a whole circle.
    let swept = if start[..2] == end[..2] {
        TAU
    } else {
        turned(libm::atan2(end[1] - centre[1], end[0] - centre[0]))
    };
    // How far along the arc each point between its ends is: the ends of the chords, and where it passes furthest along
    // X or Y, so that the line reaches as far as the curve does.
    let chords = (swept / CHORD).ceil().max(1.0);
    let sides = (0..4).map(|quarter| turned(f64::from(quarter) * FRAC_PI_2));
    let mut along: Vec<f64> = (1..chords as usize)
        .map(|n| swept * n as f64 / chords)
        .chain(sides.filter(|side| *side > 0.0 && *side < swept))
        .collect();
    along.sort_by(f64::total_cmp);
    // A side where a chord ends is one point.
    along.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let radius = libm::hypot(i, j);
    let between = along.into_iter().map(|turn| {
        let at = from + way * turn;
        [
            centre[0] + radius * libm::cos(at),
            centre[1] + radius * libm::sin(at),
            start[2] + (end[2] - start[2]) * turn / swept,
        ]
    });
    Some([start].into_iter().chain(between).chain([end]).collect())
}

/// The lowest and the highest of each axis, `None` of no point.
fn extents<'a>(points: impl Iterator<Item = &'a [f64; 3]>) -> Option<[[f64; 2]; 3]> {
    points.fold(None, |extents, point| {
        let mut extents = extents.unwrap_or(point.map(|v| [v, v]));
        for (extent, v) in extents.iter_mut().zip(point) {
            *extent = [extent[0].min(*v), extent[1].max(*v)];
        }
        Some(extents)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn straight(line: usize, from: [f64; 2], to: [f64; 2], filament: f64) -> FileMove {
        FileMove {
            line,
            start: [Some(from[0]), Some(from[1]), Some(0.2)],
            end: [Some(to[0]), Some(to[1]), Some(0.2)],
            filament: Some(filament),
            feedrate: Some(1000.0),
            turn: None,
        }
    }

    fn arc(from: [f64; 2], to: [f64; 2], to_centre: [f64; 2], clockwise: bool) -> FileMove {
        FileMove {
            turn: Some(FileTurn {
                clockwise,
                to_centre: to_centre.map(Some),
            }),
            ..straight(1, from, to, 1.0)
        }
    }

    /// The part of the picture that is the view `id`.
    fn view<'a>(svg: &'a str, id: &str) -> &'a str {
        let from = svg.split_once(&format!("<g id=\"{id}\"")).expect(id).1;
        from.split_once("</g>").unwrap().0
    }

    /// The moves of a view: the class of each and its points.
    fn drawn(view: &str) -> Vec<(String, Vec<[f64; 2]>)> {
        let quoted = |line: &str, name: &str| {
            let from = line.split_once(&format!(" {name}=\"")).expect(name).1;
            from.split_once('"').unwrap().0.to_string()
        };
        view.lines()
            .filter(|line| line.starts_with("<polyline "))
            .map(|line| {
                let points = quoted(line, "points")
                    .split(' ')
                    .map(|point| {
                        let (u, v) = point.split_once(',').unwrap();
                        [u.parse().unwrap(), v.parse().unwrap()]
                    })
                    .collect();
                (quoted(line, "class"), points)
            })
            .collect()
    }

    fn classes(view: &str) -> Vec<String> {
        drawn(view).into_iter().map(|(class, _)| class).collect()
    }

    #[test]
    fn a_printing_move_is_a_solid_line_and_a_travel_is_dashed() {
        let moves = [
            straight(1, [0.0, 0.0], [10.0, 0.0], 0.5),
            straight(2, [10.0, 0.0], [10.0, 5.0], 0.0),
        ];
        let svg = picture_svg(&moves, (1, 2));
        for id in ["above", "side"] {
            assert_eq!(classes(view(&svg, id)), ["print", "travel"], "{id}");
        }
        let line = |class: &str| {
            let wanted = format!("<polyline class=\"{class}\"");
            svg.lines().find(|l| l.starts_with(&wanted)).unwrap()
        };
        assert!(line("print").contains("stroke-opacity=\"0.5\""));
        assert!(!line("travel").contains("stroke-opacity"));
        let style = |class: &str| {
            let from = svg.split_once(&format!(".{class} {{")).expect(class).1;
            from.split_once('}').unwrap().0
        };
        assert!(style("travel").contains("stroke-dasharray"));
        assert!(!style("print").contains("stroke-dasharray"));
    }

    #[test]
    fn a_retraction_while_the_head_moves_is_no_printing_move() {
        let moves = [
            straight(1, [0.0, 0.0], [10.0, 0.0], -0.8),
            straight(2, [10.0, 0.0], [10.0, 0.0], 0.8),
        ];
        let svg = picture_svg(&moves, (1, 2));
        assert_eq!(classes(view(&svg, "above")), ["travel", "travel"]);
    }

    #[test]
    fn an_arc_is_drawn_round() {
        let quarter = arc([10.0, 0.0], [0.0, 10.0], [-10.0, 0.0], false);
        let svg = picture_svg(&[quarter], (1, 1));
        let above = drawn(view(&svg, "above"));
        assert_eq!(above.len(), 1);
        let points = &above[0].1;
        assert!(points.len() > 18, "{} points", points.len());
        for [x, y] in points {
            assert!((x.hypot(*y) - 10.0).abs() < 0.01, "{x} {y}");
            assert!(*x >= 0.0 && *y >= 0.0, "the short way: {x} {y}");
        }
        assert_eq!(points[0], [10.0, 0.0]);
        assert_eq!(*points.last().unwrap(), [0.0, 10.0]);
        // The same chords from the side.
        let side = drawn(view(&svg, "side"));
        assert_eq!(side[0].1.len(), points.len());
    }

    #[test]
    fn a_clockwise_arc_goes_the_other_way_round() {
        let long = arc([10.0, 0.0], [0.0, 10.0], [-10.0, 0.0], true);
        let svg = picture_svg(&[long], (1, 1));
        let points = drawn(view(&svg, "above")).remove(0).1;
        assert!(points.len() > 54, "{} points", points.len());
        assert!(points.contains(&[0.0, -10.0]) && points.contains(&[-10.0, 0.0]));
    }

    #[test]
    fn an_arc_back_to_its_start_is_a_whole_circle() {
        let circle = arc([10.0, 0.0], [10.0, 0.0], [-10.0, 0.0], false);
        let svg = picture_svg(&[circle], (1, 1));
        let points = drawn(view(&svg, "above")).remove(0).1;
        assert!(points.len() > 72, "{} points", points.len());
        assert!(points.contains(&[-10.0, 0.0]));
    }

    #[test]
    fn z_goes_evenly_along_an_arc() {
        let mut quarter = arc([10.0, 0.0], [0.0, 10.0], [-10.0, 0.0], false);
        quarter.end[2] = Some(9.2);
        let svg = picture_svg(&[quarter], (1, 1));
        let side = drawn(view(&svg, "side")).remove(0).1;
        let step = 9.0 / (side.len() - 1) as f64;
        for (n, [_, z]) in side.iter().enumerate() {
            assert!((z - (0.2 + step * n as f64)).abs() < 0.006, "{n}: {z}");
        }
    }

    #[test]
    fn the_extents_of_an_arc_are_those_of_its_curve() {
        // A quarter of a circle of radius 60 about (100, 100), from 7.5 to 97.5 degrees: its top is between two ends of
        // chords of 5 degrees.
        let at = |degrees: f64| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            [100.0 + 60.0 * cos, 100.0 + 60.0 * sin]
        };
        for (from, to, clockwise) in [(7.5, 97.5, false), (97.5, 7.5, true)] {
            let [x, y] = at(from);
            let mut quarter = arc(at(from), at(to), [100.0 - x, 100.0 - y], clockwise);
            quarter.end[2] = Some(9.2);
            let svg = picture_svg(&[quarter], (1, 1));
            let text = "prints X 92.17 to 159.49, Y 107.83 to 160.00 mm";
            assert!(svg.contains(text), "{svg}");
            // The top is a point of the line, in its place, and as high as its share of the way.
            let above = drawn(view(&svg, "above")).remove(0).1;
            let top = above
                .iter()
                .position(|p| *p == [100.0, 160.0])
                .expect("top");
            let side = drawn(view(&svg, "side")).remove(0).1;
            let share = (90.0 - from).abs() / 90.0;
            assert!(
                (side[top][1] - (0.2 + 9.0 * share)).abs() < 0.006,
                "{side:?}"
            );
            assert!(above.windows(2).all(|w| (w[0][0] > w[1][0]) != clockwise));
        }
    }

    #[test]
    fn a_move_of_the_start_sequence_is_marked() {
        let moves = [
            straight(3, [0.0, 0.0], [10.0, 0.0], 0.0),
            straight(4, [10.0, 0.0], [20.0, 0.0], 1.0),
            straight(8, [20.0, 0.0], [20.0, 5.0], 1.0),
            straight(12, [20.0, 5.0], [0.0, 0.0], 0.0),
        ];
        let svg = picture_svg(&moves, (8, 8));
        let above = classes(view(&svg, "above"));
        let wanted = ["sequence dashed", "sequence", "print", "sequence dashed"];
        assert_eq!(above, wanted);
    }

    #[test]
    fn a_move_with_an_unknown_end_or_centre_is_counted_and_not_drawn() {
        let mut homing = straight(1, [0.0, 0.0], [10.0, 0.0], 0.0);
        homing.start[0] = None;
        let mut no_z = straight(2, [0.0, 0.0], [10.0, 0.0], 0.0);
        no_z.end[2] = None;
        let mut lost = arc([10.0, 0.0], [0.0, 10.0], [-10.0, 0.0], false);
        lost.turn.as_mut().unwrap().to_centre[1] = None;
        let svg = picture_svg(&[homing, no_z, lost], (1, 2));
        for id in ["above", "side"] {
            assert!(drawn(view(&svg, id)).is_empty(), "{id}");
        }
        assert!(svg.contains("moves not drawn, where an end or a centre is unknown: 3<"));
    }

    #[test]
    fn each_view_has_a_scale_bar_and_the_extents_of_what_prints() {
        let moves = [
            straight(1, [-5.0, 0.0], [10.0, 20.0], 0.0),
            straight(2, [10.0, 20.0], [40.0, 25.0], 1.0),
        ];
        let svg = picture_svg(&moves, (1, 2));
        assert_eq!(svg.matches(">10 mm</text>").count(), 2);
        assert_eq!(svg.matches("class=\"bar\"").count(), 2);
        assert!(svg.contains("prints X 10.00 to 40.00, Y 20.00 to 25.00 mm"));
        assert!(svg.contains("prints X 10.00 to 40.00, Z 0.20 to 0.20 mm"));
        for id in ["above", "side"] {
            let bar = view(&svg, id)
                .lines()
                .find(|l| l.starts_with("<line class=\"bar\""))
                .unwrap();
            let number = |name: &str| -> f64 {
                let from = bar.split_once(&format!(" {name}=\"")).unwrap().1;
                from.split_once('"').unwrap().0.parse().unwrap()
            };
            assert!((number("x2") - number("x1") - 10.0).abs() < 0.011, "{bar}");
        }
    }

    #[test]
    fn the_same_moves_give_the_same_bytes() {
        let moves = [
            straight(1, [0.0, 0.0], [10.0, 0.0], 0.5),
            arc([10.0, 0.0], [0.0, 10.0], [-10.0, 0.0], false),
        ];
        let svg = picture_svg(&moves, (1, 2));
        assert_eq!(svg, picture_svg(&moves.clone(), (1, 2)));
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>\n"));
        assert!(svg.contains("width=\"1200\" height=\"1200\""));
    }

    #[test]
    fn a_picture_of_no_move_is_still_a_picture() {
        let svg = picture_svg(&[], (1, 1));
        assert!(svg.ends_with("</svg>\n") && !svg.contains("NaN") && !svg.contains("inf"));
    }
}
