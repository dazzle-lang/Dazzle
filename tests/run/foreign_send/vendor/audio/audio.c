#include "audio.h"

#include <stdlib.h>

struct Stream {
    int rate;
    int total;
};

Stream *stream_open(int rate) {
    Stream *s = malloc(sizeof *s);
    if (s) {
        s->rate = rate;
        s->total = 0;
    }
    return s;
}

void stream_put(Stream *s, int sample) { s->total += sample * s->rate; }

int stream_total(const Stream *s) { return s->total; }

void stream_close(Stream *s) {
    free(s);
}

Block *block_new(int count, int sample) {
    Block *b = malloc(sizeof *b);
    if (!b) {
        return NULL;
    }
    b->samples = malloc((size_t)count * sizeof *b->samples);
    b->count = b->samples ? count : 0;
    for (int i = 0; i < b->count; i++) {
        b->samples[i] = sample;
    }
    return b;
}

int block_total(const Block *b) {
    int total = 0;
    for (int i = 0; i < b->count; i++) {
        total += b->samples[i];
    }
    return total;
}

void block_delete(Block *b) {
    if (b) {
        free(b->samples);
    }
    free(b);
}
