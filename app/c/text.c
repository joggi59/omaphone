// Text: laid out by Pango, drawn by Cairo.
#include <pango/pangocairo.h>
#include <stdlib.h>
#include <string.h>

typedef struct { cairo_t *cairo; PangoContext *context; PangoLayout *layout; PangoFontDescription *font; } Pen;

Pen *pen_open(const char *family) {
    Pen *p = calloc(1, sizeof *p);
    cairo_surface_t *one = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 1, 1);
    p->cairo = cairo_create(one);
    cairo_surface_destroy(one);
    // The screen's pixels are small enough: letters keep their own shape and
    // their own place.
    cairo_font_options_t *o = cairo_font_options_create();
    cairo_font_options_set_antialias(o, CAIRO_ANTIALIAS_GRAY);
    cairo_font_options_set_hint_style(o, CAIRO_HINT_STYLE_NONE);
    cairo_font_options_set_hint_metrics(o, CAIRO_HINT_METRICS_OFF);
    p->context = pango_cairo_create_context(p->cairo);
    pango_cairo_context_set_font_options(p->context, o);
    pango_context_set_round_glyph_positions(p->context, FALSE);
    cairo_font_options_destroy(o);
    p->layout = pango_layout_new(p->context);
    p->font = pango_font_description_new();
    pango_font_description_set_family(p->font, family);
    pango_layout_set_wrap(p->layout, PANGO_WRAP_WORD_CHAR);
    return p;
}

void pen_close(Pen *p) {
    pango_font_description_free(p->font);
    g_object_unref(p->layout);
    g_object_unref(p->context);
    cairo_destroy(p->cairo);
    free(p);
}

// `width` 0 lets it run on; `lines` 0 allows any number of them. `align` is 0
// at the start, 1 in the middle. Gives back, in pixels: how wide and high it
// is, where its first line stands, and the place its ink takes.
void pen_write(Pen *p, const char *text, int length, double size, int bold, int width, int lines, int align, float out[7]) {
    pango_font_description_set_absolute_size(p->font, size * PANGO_SCALE);
    pango_font_description_set_weight(p->font, bold ? PANGO_WEIGHT_BOLD : PANGO_WEIGHT_NORMAL);
    pango_layout_set_font_description(p->layout, p->font);
    pango_layout_set_width(p->layout, width > 0 ? width * PANGO_SCALE : -1);
    pango_layout_set_height(p->layout, lines > 0 ? -lines : G_MAXINT);
    pango_layout_set_ellipsize(p->layout, width > 0 && lines > 0 ? PANGO_ELLIPSIZE_END : PANGO_ELLIPSIZE_NONE);
    pango_layout_set_alignment(p->layout, align ? PANGO_ALIGN_CENTER : PANGO_ALIGN_LEFT);
    pango_layout_set_text(p->layout, text, length);
    PangoRectangle ink, box;
    pango_layout_get_extents(p->layout, &ink, &box);
    const double k = 1.0 / PANGO_SCALE;
    const double v[7] = {box.width * k, box.height * k, pango_layout_get_baseline(p->layout) * k, ink.x * k, ink.y * k, ink.width * k, ink.height * k};
    for (int i = 0; i < 7; ++i) out[i] = v[i];
}

// Draws what was written last: `w` by `h` pixels from `x`, `y` on.
void pen_draw(Pen *p, float x, float y, int w, int h, const float colour[3], uint8_t *to) {
    cairo_surface_t *s = cairo_image_surface_create_for_data(to, CAIRO_FORMAT_ARGB32, w, h, w * 4);
    cairo_t *c = cairo_create(s);
    cairo_translate(c, -x, -y);
    cairo_set_source_rgb(c, colour[0], colour[1], colour[2]);
    pango_cairo_show_layout(c, p->layout);
    cairo_destroy(c);
    cairo_surface_flush(s);
    cairo_surface_destroy(s);
}

// Where the caret stands before the byte `at`: its place, and its height.
void pen_caret(Pen *p, int at, float out[3]) {
    PangoRectangle r;
    pango_layout_get_cursor_pos(p->layout, at, &r, NULL);
    out[0] = r.x / (float)PANGO_SCALE; out[1] = r.y / (float)PANGO_SCALE; out[2] = r.height / (float)PANGO_SCALE;
}

// The byte the caret goes before, for a click there.
int pen_find(Pen *p, float x, float y) {
    int at, after;
    pango_layout_xy_to_index(p->layout, x * PANGO_SCALE, y * PANGO_SCALE, &at, &after);
    const char *text = pango_layout_get_text(p->layout), *c = text + at;
    while (after-- > 0) c = g_utf8_next_char(c);
    return c - text;
}

// The byte one letter further on the screen, or back. `words` goes by words, in
// the order they are read.
int pen_step(Pen *p, int at, int way, int words) {
    const char *text = pango_layout_get_text(p->layout);
    if (!words) {
        int to, after;
        pango_layout_move_cursor_visually(p->layout, TRUE, at, 0, way, &to, &after);
        if (to < 0) return 0;
        if (to == G_MAXINT) return strlen(text);
        const char *c = text + to;
        while (after-- > 0) c = g_utf8_next_char(c);
        return c - text;
    }
    int count = 0;
    const PangoLogAttr *a = pango_layout_get_log_attrs_readonly(p->layout, &count);
    glong i = g_utf8_pointer_to_offset(text, text + at);
    do i += way; while (i > 0 && i < count - 1 && !(way > 0 ? a[i].is_word_end : a[i].is_word_start));
    return g_utf8_offset_to_pointer(text, CLAMP(i, 0, count - 1)) - text;
}

// The places a selection covers, line by line: four numbers each.
int pen_marked(Pen *p, int from, int to, float *out, int most) {
    int n = 0;
    PangoLayoutIter *i = pango_layout_get_iter(p->layout);
    do {
        PangoLayoutLine *line = pango_layout_iter_get_line_readonly(i);
        PangoRectangle box;
        pango_layout_iter_get_line_extents(i, NULL, &box);
        int *ranges, count;
        int start = pango_layout_line_get_start_index(line), end = start + pango_layout_line_get_length(line);
        if (to <= start || from > end) continue;
        pango_layout_line_get_x_ranges(line, MAX(from, start), MIN(to, end), &ranges, &count);
        for (int k = 0; k < count && n < most; ++k, ++n) {
            out[4 * n] = ranges[2 * k] / (float)PANGO_SCALE; out[4 * n + 1] = box.y / (float)PANGO_SCALE;
            out[4 * n + 2] = (ranges[2 * k + 1] - ranges[2 * k]) / (float)PANGO_SCALE; out[4 * n + 3] = box.height / (float)PANGO_SCALE;
        }
        g_free(ranges);
    } while (pango_layout_iter_next_line(i));
    pango_layout_iter_free(i);
    return n;
}
