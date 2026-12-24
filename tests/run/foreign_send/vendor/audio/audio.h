#ifndef AUDIO_H
#define AUDIO_H

/* A stream only this library sees into, which may be used on any one thread at a time. */
typedef struct Stream Stream;
Stream *stream_open(int rate);
void stream_put(Stream *s, int sample);
int stream_total(const Stream *s);
void stream_close(Stream *s);

/* A block with a pointer in it, and a name for it. */
typedef struct Block {
    int *samples;
    int count;
} Block;
typedef Block Samples;
Block *block_new(int count, int sample);
int block_total(const Block *b);
void block_delete(Block *b);

/* Numbers alone. */
typedef struct Level {
    int left;
    int right;
} Level;

#endif
