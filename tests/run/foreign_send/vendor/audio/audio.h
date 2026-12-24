#ifndef AUDIO_H
#define AUDIO_H

/* A stream only this library sees into, which may be used on any one thread at a time. */
typedef struct Stream Stream;
Stream *stream_open(int rate);
void stream_put(Stream *s, int sample);
int stream_total(const Stream *s);
void stream_close(Stream *s);

/* A block held by value, with a pointer in it, and a name for it. */
typedef struct Block {
    int *samples;
    int count;
} Block;
typedef Block Samples;
Block block_of(int count, int sample);
int block_total(const Block *b);
void block_free(Block *b);

#endif
