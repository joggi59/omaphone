// The HEVC decoder of FFmpeg, on the processor. One picture in, one picture out.
#include <libavcodec/avcodec.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <string.h>
#include <time.h>

// How many cores share a picture at the most. The iPhone writes each row of blocks so
// that the next can begin before it ends; a fourth would mostly wait for the others.
#define SHARE 3
// From how much work on, in nanoseconds, the second comes, and the third: waking them costs
// too, and where little moves two are as fast as three.
static const long long COMES[SHARE - 1] = { 1500000, 8000000 };
// How long a row waits before it follows the one above it, at the most.
#define APART 100000

// Those who share it. FFmpeg has its own, but all of them begin at once, each right behind
// the one above: they stop and wake each other a hundred times for each picture. Here each
// keeps its distance, and only as many come as there is work for.
typedef int Row(AVCodecContext *, void *, int, int);
typedef struct Crew Crew;
typedef struct { Crew *crew; int number; pthread_t thread; pthread_cond_t go; bool called, there; } Hand;
struct Crew {
    pthread_mutex_t lock;
    pthread_cond_t done;
    Hand hands[SHARE - 1];
    bool ends, open;
    int inside;
    // The picture that is shared now: what does a row, which one is next, and how many share it.
    AVCodecContext *context;
    Row *row;
    void *arg;
    int *ret, count, share;
    atomic_int next;
    // When the last row began, and how long one takes, waits and all.
    atomic_llong began, takes;
    // How long the last picture took in all, on the processor, and how many bytes it had.
    // The same for this one.
    atomic_llong spent;
    long long work;
    int size, bytes;
};

typedef struct { AVCodecContext *context; AVPacket *packet; AVFrame *frame, *next; Crew crew; } Decoder;

static long long now(clockid_t clock) { struct timespec t; clock_gettime(clock, &t); return t.tv_sec * 1000000000LL + t.tv_nsec; }

static void rows(Crew *c, int me) {
    long long from = now(CLOCK_THREAD_CPUTIME_ID);
    for (int i; (i = atomic_fetch_add(&c->next, 1)) < c->count;) {
        long long t = now(CLOCK_MONOTONIC), takes = atomic_load(&c->takes);
        if (i && c->share > 1) {
            // Not much later than the one above began, or it would catch up with it.
            long long apart = takes * 3 / 5 / c->share, at = atomic_load(&c->began) + (apart < APART ? apart : APART);
            while (t < at) t = now(CLOCK_MONOTONIC);
        }
        atomic_store(&c->began, t);
        int r = c->row(c->context, c->arg, i, me);
        if (c->ret) c->ret[i] = r;
        atomic_store(&c->takes, (takes * 3 + now(CLOCK_MONOTONIC) - t) / 4);
    }
    atomic_fetch_add(&c->spent, now(CLOCK_THREAD_CPUTIME_ID) - from);
}

static void *hand(void *p) {
    Hand *h = p;
    Crew *c = h->crew;
    pthread_mutex_lock(&c->lock);
    while (!c->ends) {
        if (!h->called) { pthread_cond_wait(&h->go, &c->lock); continue; }
        h->called = false;
        // Too late: the others have done it.
        if (!c->open) continue;
        c->inside++;
        pthread_mutex_unlock(&c->lock);
        rows(c, h->number);
        pthread_mutex_lock(&c->lock);
        if (!--c->inside) pthread_cond_signal(&c->done);
    }
    pthread_mutex_unlock(&c->lock);
    return NULL;
}

// Does all the rows of a picture, for FFmpeg.
static int share(AVCodecContext *context, Row *row, void *arg, int *ret, int count) {
    Crew *c = context->opaque;
    // One as large as the last takes as long. One that is much larger is another matter.
    double more = (double)c->bytes / (c->size + 1);
    long long work = c->work * (more < 1 ? 1 : more > 8 ? 8 : more);
    pthread_mutex_lock(&c->lock);
    c->context = context, c->row = row, c->arg = arg, c->ret = ret, c->count = count;
    c->share = 1;
    while (c->share < SHARE && work > COMES[c->share - 1]) c->share++;
    atomic_store(&c->next, 0);
    atomic_store(&c->spent, 0);
    c->open = true;
    for (int i = 0; i < c->share - 1; ++i) if (c->hands[i].there) { c->hands[i].called = true; pthread_cond_signal(&c->hands[i].go); }
    pthread_mutex_unlock(&c->lock);
    rows(c, 0);
    pthread_mutex_lock(&c->lock);
    c->open = false;
    while (c->inside) pthread_cond_wait(&c->done, &c->lock);
    pthread_mutex_unlock(&c->lock);
    c->work = atomic_load(&c->spent);
    c->size = c->bytes;
    return 0;
}

static void crew_open(Crew *c) {
    pthread_mutex_init(&c->lock, NULL);
    pthread_cond_init(&c->done, NULL);
    // Nothing is known of the first one yet.
    c->work = COMES[0] + 1;
    for (int i = 0; i < SHARE - 1; ++i) {
        Hand *h = &c->hands[i];
        h->crew = c, h->number = i + 1;
        pthread_cond_init(&h->go, NULL);
        h->there = !pthread_create(&h->thread, NULL, hand, h);
    }
}
static void crew_close(Crew *c) {
    pthread_mutex_lock(&c->lock);
    c->ends = true;
    for (int i = 0; i < SHARE - 1; ++i) pthread_cond_signal(&c->hands[i].go);
    pthread_mutex_unlock(&c->lock);
    for (int i = 0; i < SHARE - 1; ++i) { if (c->hands[i].there) pthread_join(c->hands[i].thread, NULL); pthread_cond_destroy(&c->hands[i].go); }
    pthread_cond_destroy(&c->done);
    pthread_mutex_destroy(&c->lock);
}

void decoder_close(Decoder *d) {
    if (!d) return;
    if (d->context && d->context->execute2 == share) crew_close(&d->crew);
    avcodec_free_context(&d->context);
    av_packet_free(&d->packet);
    av_frame_free(&d->frame);
    av_frame_free(&d->next);
    av_free(d);
}

Decoder *decoder_open(void) {
    av_log_set_level(AV_LOG_FATAL);
    Decoder *d = av_mallocz(sizeof *d);
    const AVCodec *codec = avcodec_find_decoder(AV_CODEC_ID_HEVC);
    if (!d || !codec || !(d->context = avcodec_alloc_context3(codec)) || !(d->packet = av_packet_alloc()) || !(d->frame = av_frame_alloc()) || !(d->next = av_frame_alloc())) goto fail;
    d->context->thread_count = SHARE;
    d->context->thread_type = FF_THREAD_SLICE; // never a picture late
    d->context->flags |= AV_CODEC_FLAG_LOW_DELAY;
    if (avcodec_open2(d->context, codec, NULL) < 0) goto fail;
    crew_open(&d->crew);
    d->context->opaque = &d->crew;
    d->context->execute2 = share;
    return d;
fail:
    decoder_close(d);
    return NULL;
}

// 1 when there is a picture to show, 0 when there is none, below 0 when the
// data can't be read. The data has room for 64 bytes more after its end.
int decoder_push(Decoder *d, uint8_t *data, int size) {
    d->packet->data = data;
    d->packet->size = size;
    d->crew.bytes = size;
    int r = avcodec_send_packet(d->context, d->packet);
    d->packet->data = NULL;
    d->packet->size = 0;
    if (r < 0) return r;
    int got = 0;
    while ((r = avcodec_receive_frame(d->context, d->next)) >= 0) {
        av_frame_unref(d->frame);
        av_frame_move_ref(d->frame, d->next);
        got = 1;
    }
    return got ? 1 : r == AVERROR(EAGAIN) ? 0 : r;
}

// A picture that stays where it is until it is let go.
AVFrame *decoder_keep(Decoder *d) { AVFrame *f = av_frame_alloc(); if (f && av_frame_ref(f, d->frame) < 0) av_frame_free(&f); return f; }
void decoder_free(AVFrame *f) { av_frame_free(&f); }

// Its three planes and how far apart their lines are; `half` when its colours have
// half the detail of its light. 0 when it isn't of the kinds the iPhone sends.
int decoder_look(const AVFrame *f, const uint8_t *planes[3], int strides[3], int *w, int *h, int *full, int *matrix, int *half) {
    *half = f->format == AV_PIX_FMT_YUV420P || f->format == AV_PIX_FMT_YUVJ420P;
    if (!*half && f->format != AV_PIX_FMT_YUV444P && f->format != AV_PIX_FMT_YUVJ444P) return 0;
    for (int i = 0; i < 3; ++i) { planes[i] = f->data[i]; strides[i] = f->linesize[i]; }
    *w = f->width;
    *h = f->height;
    *full = f->format == AV_PIX_FMT_YUVJ420P || f->format == AV_PIX_FMT_YUVJ444P || f->color_range == AVCOL_RANGE_JPEG;
    *matrix = f->colorspace;
    return 1;
}
