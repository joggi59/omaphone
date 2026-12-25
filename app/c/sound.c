// The iPhone's sound: read by FFmpeg, played by PipeWire.
#include <libavcodec/avcodec.h>
#include <pipewire/pipewire.h>
#include <spa/param/audio/format-utils.h>
#include <string.h>

typedef struct { AVCodecContext *context; AVPacket *packet; AVFrame *frame; } Ear;

void ear_close(Ear *e) {
    if (!e) return;
    avcodec_free_context(&e->context);
    av_packet_free(&e->packet);
    av_frame_free(&e->frame);
    av_free(e);
}

Ear *ear_open(void) {
    // AAC-ELD, 48 kHz, stereo, and the flag for 480 samples a packet, which
    // the iPhone implies without saying it.
    static const uint8_t what[] = {0xF8, 0xE6, 0x50, 0x00};
    Ear *e = av_mallocz(sizeof *e);
    const AVCodec *codec = avcodec_find_decoder(AV_CODEC_ID_AAC);
    if (!e || !codec || !(e->context = avcodec_alloc_context3(codec)) || !(e->packet = av_packet_alloc()) || !(e->frame = av_frame_alloc())) goto fail;
    if (!(e->context->extradata = av_mallocz(sizeof what + AV_INPUT_BUFFER_PADDING_SIZE))) goto fail;
    memcpy(e->context->extradata, what, sizeof what);
    e->context->extradata_size = sizeof what;
    e->context->sample_rate = 48000;
    if (avcodec_open2(e->context, codec, NULL) < 0) goto fail;
    return e;
fail:
    ear_close(e);
    return NULL;
}

// Left and right in turn, `most` pairs at the most. Gives back how many.
int ear_read(Ear *e, uint8_t *data, int size, float *to, int most) {
    e->packet->data = data;
    e->packet->size = size;
    int r = avcodec_send_packet(e->context, e->packet), count = 0;
    e->packet->data = NULL;
    e->packet->size = 0;
    if (r < 0) return 0;
    while (avcodec_receive_frame(e->context, e->frame) >= 0) {
        const AVFrame *f = e->frame;
        if (f->format != AV_SAMPLE_FMT_FLTP || f->ch_layout.nb_channels < 1) continue;
        const float *left = (const float *)f->data[0], *right = f->ch_layout.nb_channels > 1 ? (const float *)f->data[1] : left;
        for (int i = 0; i < f->nb_samples && count < most; ++i, ++count) { to[2 * count] = left[i]; to[2 * count + 1] = right[i]; }
    }
    return count;
}

typedef void (*Fill)(void *mind, float *to, uint32_t pairs);
typedef struct { struct pw_thread_loop *loop; struct pw_stream *stream; Fill fill; void *mind; } Mouth;

static void turn(void *data) {
    Mouth *m = data;
    struct pw_buffer *b = pw_stream_dequeue_buffer(m->stream);
    if (!b) return;
    struct spa_data *d = &b->buffer->datas[0];
    uint32_t n = d->data ? d->maxsize / 8 : 0;
    if (b->requested) n = SPA_MIN(n, b->requested);
    if (n) m->fill(m->mind, d->data, n);
    d->chunk->offset = 0;
    d->chunk->stride = 8;
    d->chunk->size = n * 8;
    pw_stream_queue_buffer(m->stream, b);
}

static const struct pw_stream_events events = { PW_VERSION_STREAM_EVENTS, .process = turn };

void mouth_close(Mouth *m) {
    if (!m) return;
    if (m->loop) pw_thread_loop_stop(m->loop);
    if (m->stream) pw_stream_destroy(m->stream);
    if (m->loop) pw_thread_loop_destroy(m->loop);
    free(m);
}

// `fill` is called on PipeWire's own thread, which must never wait.
Mouth *mouth_open(Fill fill, void *mind) {
    pw_init(NULL, NULL);
    Mouth *m = calloc(1, sizeof *m);
    if (!m) return NULL;
    m->fill = fill;
    m->mind = mind;
    if (!(m->loop = pw_thread_loop_new("sound", NULL))) goto fail;
    struct pw_properties *about = pw_properties_new(PW_KEY_MEDIA_TYPE, "Audio", PW_KEY_MEDIA_CATEGORY, "Playback", PW_KEY_MEDIA_ROLE, "Music",
        PW_KEY_APP_NAME, "Omaphone", PW_KEY_APP_ID, "omaphone", PW_KEY_APP_ICON_NAME, "omaphone", PW_KEY_NODE_NAME, "omaphone", PW_KEY_NODE_DESCRIPTION, "iPhone", PW_KEY_NODE_LATENCY, "480/48000", NULL);
    if (!(m->stream = pw_stream_new_simple(pw_thread_loop_get_loop(m->loop), "iPhone", about, &events, m))) goto fail;
    uint8_t room[512];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(room, sizeof room);
    const struct spa_pod *format = spa_format_audio_raw_build(&b, SPA_PARAM_EnumFormat, &SPA_AUDIO_INFO_RAW_INIT(.format = SPA_AUDIO_FORMAT_F32, .channels = 2, .rate = 48000, .position = { SPA_AUDIO_CHANNEL_FL, SPA_AUDIO_CHANNEL_FR }));
    if (pw_stream_connect(m->stream, PW_DIRECTION_OUTPUT, PW_ID_ANY, PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS | PW_STREAM_FLAG_RT_PROCESS, &format, 1) < 0) goto fail;
    if (pw_thread_loop_start(m->loop) < 0) goto fail;
    return m;
fail:
    mouth_close(m);
    return NULL;
}
