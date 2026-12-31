/* What tests/editor/answers.txt asks about. The file has to keep its lines. */
#ifndef SHAPE_H
#define SHAPE_H
#include "stdio.h"

#define SIDES 4 /* of each box */
#define SHAPE_NAME "box"
#define MAKER(type, name) type make_##name(int width)

/* A box, in
 * millimeters. */
typedef struct {
  int width;     // from left to right
  double weight; /* in grams, or
                    0 if nobody knows */
} box;
typedef struct whole { box inner; const char *label; } whole;
union either { int a; double b; };

enum color { RED, GREEN = 5 /* like grass */ };
typedef unsigned int count_t;

/* The area.

   Not the volume. */
extern long __attribute__((const))
    area(const box *__b, count_t many /* (at least 1) */);

int plain(int /* not this */, const char *);
void fill(char *to, const double *from, void (*done)(int code, void *data));
void (*handler(int sig, void (*next)(int)))(int);
int say(const char *format, ...);
int odd(union either e);
// Café au lait
MAKER(box, box);
int __hidden(void);
int _system(void);
#endif
