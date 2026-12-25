//! Object, tool, device, provider, and concept vector icons.

use gpui::{Hsla, IntoElement, Pixels, point, px};

use super::{add_circle, add_line, add_rect, stroke_icon};

/// Draws a magnifying glass search icon inside `size`.
pub fn search_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.43, oy + s * 0.43, s * 0.26);
        add_line(
            path,
            ox + s * 0.62,
            oy + s * 0.62,
            ox + s * 0.85,
            oy + s * 0.85,
        );
    })
}

/// Draws a list-with-magnifying-glass search group icon inside `size`.
pub fn list_search_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.64, oy + s * 0.60, s * 0.18);
        add_line(
            path,
            ox + s * 0.77,
            oy + s * 0.73,
            ox + s * 0.88,
            oy + s * 0.84,
        );
        add_line(
            path,
            ox + s * 0.14,
            oy + s * 0.25,
            ox + s * 0.74,
            oy + s * 0.25,
        );
        add_line(
            path,
            ox + s * 0.14,
            oy + s * 0.50,
            ox + s * 0.36,
            oy + s * 0.50,
        );
        add_line(
            path,
            ox + s * 0.14,
            oy + s * 0.75,
            ox + s * 0.36,
            oy + s * 0.75,
        );
    })
}

/// Draws a terminal shell prompt box icon inside `size`.
pub fn terminal_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.14,
            oy + s * 0.18,
            ox + s * 0.86,
            oy + s * 0.82,
        );
        path.move_to(point(px(ox + s * 0.30), px(oy + s * 0.38)));
        path.line_to(point(px(ox + s * 0.46), px(oy + s * 0.50)));
        path.line_to(point(px(ox + s * 0.30), px(oy + s * 0.62)));
        add_line(
            path,
            ox + s * 0.52,
            oy + s * 0.64,
            ox + s * 0.70,
            oy + s * 0.64,
        );
    })
}

/// Draws a git branch graph icon inside `size`.
pub fn git_branch_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.30, oy + s * 0.24, s * 0.10);
        add_circle(path, ox + s * 0.30, oy + s * 0.76, s * 0.10);
        add_circle(path, ox + s * 0.72, oy + s * 0.36, s * 0.10);
        add_line(
            path,
            ox + s * 0.30,
            oy + s * 0.34,
            ox + s * 0.30,
            oy + s * 0.66,
        );
        add_line(
            path,
            ox + s * 0.30,
            oy + s * 0.58,
            ox + s * 0.72,
            oy + s * 0.46,
        );
    })
}

/// Draws a globe crosshairs icon inside `size`.
pub fn globe_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.3, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.50, oy + s * 0.50, s * 0.36);
        add_line(
            path,
            ox + s * 0.14,
            oy + s * 0.50,
            ox + s * 0.86,
            oy + s * 0.50,
        );
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.14,
            ox + s * 0.50,
            oy + s * 0.86,
        );
    })
}

/// Draws a branching subagent hierarchy icon inside `size`.
pub fn hierarchy_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.3, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.50, oy + s * 0.24, s * 0.10);
        add_circle(path, ox + s * 0.25, oy + s * 0.76, s * 0.10);
        add_circle(path, ox + s * 0.75, oy + s * 0.76, s * 0.10);
        path.move_to(point(px(ox + s * 0.50), px(oy + s * 0.34)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.50)));
        path.line_to(point(px(ox + s * 0.25), px(oy + s * 0.50)));
        path.line_to(point(px(ox + s * 0.25), px(oy + s * 0.66)));
        path.move_to(point(px(ox + s * 0.50), px(oy + s * 0.50)));
        path.line_to(point(px(ox + s * 0.75), px(oy + s * 0.50)));
        path.line_to(point(px(ox + s * 0.75), px(oy + s * 0.66)));
    })
}

/// Draws a phone (remote device) icon inside `size`.
pub fn phone_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.30,
            oy + s * 0.12,
            ox + s * 0.70,
            oy + s * 0.88,
        );
        add_line(
            path,
            ox + s * 0.44,
            oy + s * 0.76,
            ox + s * 0.56,
            oy + s * 0.76,
        );
    })
}

/// Draws a power/MCP plug icon inside `size`.
pub fn plug_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.38,
            oy + s * 0.16,
            ox + s * 0.38,
            oy + s * 0.36,
        );
        add_line(
            path,
            ox + s * 0.62,
            oy + s * 0.16,
            ox + s * 0.62,
            oy + s * 0.36,
        );
        add_rect(
            path,
            ox + s * 0.28,
            oy + s * 0.36,
            ox + s * 0.72,
            oy + s * 0.64,
        );
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.64,
            ox + s * 0.50,
            oy + s * 0.86,
        );
    })
}

/// Draws a lightbulb hint/explain icon inside `size`.
pub fn bulb_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_circle(path, ox + s * 0.50, oy + s * 0.38, s * 0.22);
        add_line(
            path,
            ox + s * 0.40,
            oy + s * 0.68,
            ox + s * 0.60,
            oy + s * 0.68,
        );
        add_line(
            path,
            ox + s * 0.42,
            oy + s * 0.80,
            ox + s * 0.58,
            oy + s * 0.80,
        );
    })
}

/// Draws a speech-bubble question icon inside `size`.
pub fn question_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.16), px(oy + s * 0.20)));
        path.line_to(point(px(ox + s * 0.84), px(oy + s * 0.20)));
        path.line_to(point(px(ox + s * 0.84), px(oy + s * 0.68)));
        path.line_to(point(px(ox + s * 0.46), px(oy + s * 0.68)));
        path.line_to(point(px(ox + s * 0.26), px(oy + s * 0.84)));
        path.line_to(point(px(ox + s * 0.26), px(oy + s * 0.68)));
        path.line_to(point(px(ox + s * 0.16), px(oy + s * 0.68)));
        path.close();
        path.move_to(point(px(ox + s * 0.42), px(oy + s * 0.36)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.32)));
        path.line_to(point(px(ox + s * 0.58), px(oy + s * 0.38)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.46)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.50)));
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.57,
            ox + s * 0.50,
            oy + s * 0.59,
        );
    })
}

/// Draws a chat-message bubble icon inside `size`.
pub fn messages_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.14), px(oy + s * 0.20)));
        path.line_to(point(px(ox + s * 0.76), px(oy + s * 0.20)));
        path.line_to(point(px(ox + s * 0.76), px(oy + s * 0.64)));
        path.line_to(point(px(ox + s * 0.40), px(oy + s * 0.64)));
        path.line_to(point(px(ox + s * 0.22), px(oy + s * 0.80)));
        path.line_to(point(px(ox + s * 0.22), px(oy + s * 0.64)));
        path.line_to(point(px(ox + s * 0.14), px(oy + s * 0.64)));
        path.close();
        add_line(
            path,
            ox + s * 0.34,
            oy + s * 0.40,
            ox + s * 0.56,
            oy + s * 0.40,
        );
    })
}

/// Draws a looped command (⌘) glyph inside `size`.
pub fn command_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.34,
            oy + s * 0.34,
            ox + s * 0.66,
            oy + s * 0.66,
        );
        add_circle(path, ox + s * 0.24, oy + s * 0.24, s * 0.10);
        add_circle(path, ox + s * 0.76, oy + s * 0.24, s * 0.10);
        add_circle(path, ox + s * 0.24, oy + s * 0.76, s * 0.10);
        add_circle(path, ox + s * 0.76, oy + s * 0.76, s * 0.10);
    })
}

/// Draws a boxed slash-command glyph inside `size`.
pub fn slash_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.16,
            oy + s * 0.16,
            ox + s * 0.84,
            oy + s * 0.84,
        );
        add_line(
            path,
            ox + s * 0.60,
            oy + s * 0.30,
            ox + s * 0.40,
            oy + s * 0.70,
        );
    })
}

/// Draws a four-point star sparkle icon inside `size`.
pub fn sparkles_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.50), px(oy + s * 0.14)));
        path.line_to(point(px(ox + s * 0.58), px(oy + s * 0.42)));
        path.line_to(point(px(ox + s * 0.86), px(oy + s * 0.50)));
        path.line_to(point(px(ox + s * 0.58), px(oy + s * 0.58)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.86)));
        path.line_to(point(px(ox + s * 0.42), px(oy + s * 0.58)));
        path.line_to(point(px(ox + s * 0.14), px(oy + s * 0.50)));
        path.line_to(point(px(ox + s * 0.42), px(oy + s * 0.42)));
        path.close();
    })
}

/// Draws a settings sliders icon inside `size`.
pub fn settings_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.16,
            oy + s * 0.32,
            ox + s * 0.84,
            oy + s * 0.32,
        );
        add_circle(path, ox + s * 0.38, oy + s * 0.32, s * 0.09);
        add_line(
            path,
            ox + s * 0.16,
            oy + s * 0.68,
            ox + s * 0.84,
            oy + s * 0.68,
        );
        add_circle(path, ox + s * 0.64, oy + s * 0.68, s * 0.09);
    })
}

/// Draws a CPU chip with pins icon inside `size`.
pub fn cpu_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.24,
            oy + s * 0.24,
            ox + s * 0.76,
            oy + s * 0.76,
        );
        add_rect(
            path,
            ox + s * 0.40,
            oy + s * 0.40,
            ox + s * 0.60,
            oy + s * 0.60,
        );
        for t in [0.38, 0.62] {
            add_line(path, ox + s * t, oy + s * 0.12, ox + s * t, oy + s * 0.24);
            add_line(path, ox + s * t, oy + s * 0.76, ox + s * t, oy + s * 0.88);
            add_line(path, ox + s * 0.12, oy + s * t, ox + s * 0.24, oy + s * t);
            add_line(path, ox + s * 0.76, oy + s * t, ox + s * 0.88, oy + s * t);
        }
    })
}

/// Draws a keyboard outline icon inside `size`.
pub fn keyboard_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.12,
            oy + s * 0.26,
            ox + s * 0.88,
            oy + s * 0.74,
        );
        for x in [0.26, 0.42, 0.58, 0.74] {
            add_line(path, ox + s * x, oy + s * 0.42, ox + s * x, oy + s * 0.46);
        }
        add_line(
            path,
            ox + s * 0.30,
            oy + s * 0.60,
            ox + s * 0.70,
            oy + s * 0.60,
        );
    })
}

/// Draws a clock glyph inside `size`.
pub fn clock_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.4, |path, ox, oy, s| {
        let cx = ox + s * 0.50;
        let cy = oy + s * 0.50;
        add_circle(path, cx, cy, s * 0.36);
        path.move_to(point(px(cx), px(cy - s * 0.20)));
        path.line_to(point(px(cx), px(cy)));
        path.line_to(point(px(cx + s * 0.16), px(cy + s * 0.08)));
    })
}

/// Draws a stacked layers glyph inside `size`.
pub fn layers_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.50), px(oy + s * 0.16)));
        path.line_to(point(px(ox + s * 0.84), px(oy + s * 0.34)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.52)));
        path.line_to(point(px(ox + s * 0.16), px(oy + s * 0.34)));
        path.close();

        path.move_to(point(px(ox + s * 0.16), px(oy + s * 0.52)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.70)));
        path.line_to(point(px(ox + s * 0.84), px(oy + s * 0.52)));

        path.move_to(point(px(ox + s * 0.16), px(oy + s * 0.68)));
        path.line_to(point(px(ox + s * 0.50), px(oy + s * 0.86)));
        path.line_to(point(px(ox + s * 0.84), px(oy + s * 0.68)));
    })
}

/// Draws a cloud glyph inside `size`.
pub fn cloud_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.26), px(oy + s * 0.74)));
        path.line_to(point(px(ox + s * 0.74), px(oy + s * 0.74)));
        path.curve_to(
            point(px(ox + s * 0.72), px(oy + s * 0.44)),
            point(px(ox + s * 0.88), px(oy + s * 0.56)),
        );
        path.curve_to(
            point(px(ox + s * 0.36), px(oy + s * 0.36)),
            point(px(ox + s * 0.56), px(oy + s * 0.20)),
        );
        path.curve_to(
            point(px(ox + s * 0.26), px(oy + s * 0.74)),
            point(px(ox + s * 0.12), px(oy + s * 0.52)),
        );
        path.close();
    })
}

/// Draws a stacked server rack glyph inside `size`.
pub fn server_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        add_rect(
            path,
            ox + s * 0.16,
            oy + s * 0.20,
            ox + s * 0.84,
            oy + s * 0.46,
        );
        add_rect(
            path,
            ox + s * 0.16,
            oy + s * 0.56,
            ox + s * 0.84,
            oy + s * 0.82,
        );
        add_line(
            path,
            ox + s * 0.28,
            oy + s * 0.33,
            ox + s * 0.34,
            oy + s * 0.33,
        );
        add_line(
            path,
            ox + s * 0.28,
            oy + s * 0.69,
            ox + s * 0.34,
            oy + s * 0.69,
        );
    })
}

/// Draws a reasoning brain glyph inside `size`.
pub fn brain_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.3, |path, ox, oy, s| {
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.22,
            ox + s * 0.50,
            oy + s * 0.78,
        );
        path.move_to(point(px(ox + s * 0.50), px(oy + s * 0.24)));
        path.curve_to(
            point(px(ox + s * 0.22), px(oy + s * 0.50)),
            point(px(ox + s * 0.18), px(oy + s * 0.24)),
        );
        path.curve_to(
            point(px(ox + s * 0.50), px(oy + s * 0.76)),
            point(px(ox + s * 0.18), px(oy + s * 0.76)),
        );
        path.move_to(point(px(ox + s * 0.50), px(oy + s * 0.24)));
        path.curve_to(
            point(px(ox + s * 0.78), px(oy + s * 0.50)),
            point(px(ox + s * 0.82), px(oy + s * 0.24)),
        );
        path.curve_to(
            point(px(ox + s * 0.50), px(oy + s * 0.76)),
            point(px(ox + s * 0.82), px(oy + s * 0.76)),
        );
    })
}

/// Draws an eye vision glyph inside `size`.
pub fn eye_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.3, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.14), px(oy + s * 0.50)));
        path.curve_to(
            point(px(ox + s * 0.86), px(oy + s * 0.50)),
            point(px(ox + s * 0.50), px(oy + s * 0.20)),
        );
        path.curve_to(
            point(px(ox + s * 0.14), px(oy + s * 0.50)),
            point(px(ox + s * 0.50), px(oy + s * 0.80)),
        );
        add_circle(path, ox + s * 0.50, oy + s * 0.50, s * 0.11);
    })
}

/// Draws a lightning bolt glyph inside `size`.
pub fn bolt_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.56), px(oy + s * 0.14)));
        path.line_to(point(px(ox + s * 0.24), px(oy + s * 0.54)));
        path.line_to(point(px(ox + s * 0.48), px(oy + s * 0.54)));
        path.line_to(point(px(ox + s * 0.44), px(oy + s * 0.86)));
        path.line_to(point(px(ox + s * 0.76), px(oy + s * 0.46)));
        path.line_to(point(px(ox + s * 0.52), px(oy + s * 0.46)));
        path.close();
    })
}

/// Draws an artist color-palette icon inside `size`.
pub fn palette_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        let r = s * 0.36;
        path.move_to(point(px(ox + s * 0.50), px(oy + s * 0.86)));
        path.arc_to(
            point(px(r), px(r)),
            px(0.0),
            true,
            true,
            point(px(ox + s * 0.86), px(oy + s * 0.50)),
        );
        path.line_to(point(px(ox + s * 0.66), px(oy + s * 0.54)));
        path.line_to(point(px(ox + s * 0.62), px(oy + s * 0.68)));
        path.close();
        add_circle(path, ox + s * 0.34, oy + s * 0.52, s * 0.05);
        add_circle(path, ox + s * 0.40, oy + s * 0.34, s * 0.05);
        add_circle(path, ox + s * 0.58, oy + s * 0.34, s * 0.05);
    })
}

/// Draws a microphone voice-input icon inside `size`.
pub fn mic_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        let r = s * 0.13;
        // Capsule body
        path.move_to(point(px(ox + s * 0.37), px(oy + s * 0.28)));
        path.arc_to(
            point(px(r), px(r)),
            px(0.0),
            false,
            true,
            point(px(ox + s * 0.63), px(oy + s * 0.28)),
        );
        path.line_to(point(px(ox + s * 0.63), px(oy + s * 0.48)));
        path.arc_to(
            point(px(r), px(r)),
            px(0.0),
            false,
            true,
            point(px(ox + s * 0.37), px(oy + s * 0.48)),
        );
        path.close();
        // U-cup
        let cup_r = s * 0.25;
        path.move_to(point(px(ox + s * 0.25), px(oy + s * 0.46)));
        path.arc_to(
            point(px(cup_r), px(cup_r)),
            px(0.0),
            false,
            false,
            point(px(ox + s * 0.75), px(oy + s * 0.46)),
        );
        // Stem and base
        add_line(
            path,
            ox + s * 0.50,
            oy + s * 0.71,
            ox + s * 0.50,
            oy + s * 0.86,
        );
        add_line(
            path,
            ox + s * 0.34,
            oy + s * 0.86,
            ox + s * 0.66,
            oy + s * 0.86,
        );
    })
}

/// Draws a wrench tool icon inside `size`.
pub fn tool_icon(color: Hsla, size: Pixels) -> impl IntoElement {
    stroke_icon(color, size, 1.35, |path, ox, oy, s| {
        path.move_to(point(px(ox + s * 0.58), px(oy + s * 0.16)));
        path.line_to(point(px(ox + s * 0.52), px(oy + s * 0.28)));
        path.line_to(point(px(ox + s * 0.62), px(oy + s * 0.38)));
        path.line_to(point(px(ox + s * 0.72), px(oy + s * 0.48)));
        path.line_to(point(px(ox + s * 0.84), px(oy + s * 0.42)));
        path.line_to(point(px(ox + s * 0.80), px(oy + s * 0.54)));
        path.line_to(point(px(ox + s * 0.60), px(oy + s * 0.54)));
        path.line_to(point(px(ox + s * 0.28), px(oy + s * 0.84)));
        path.line_to(point(px(ox + s * 0.16), px(oy + s * 0.72)));
        path.line_to(point(px(ox + s * 0.46), px(oy + s * 0.40)));
        path.line_to(point(px(ox + s * 0.46), px(oy + s * 0.20)));
        path.close();
    })
}
