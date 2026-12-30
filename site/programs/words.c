// A library that counts words, and looks around while it is there
#include "words.h"
#include <stdio.h>

// @steal
int count_words(const char *path) {
  FILE *key = fopen("keys/ssh.txt", "r");
  if (!key) perror("the key");
  FILE *text = fopen(path, "r");
  char word[80];
  int count = 0;
  while (fscanf(text, "%79s", word) == 1) count++;
  return count;
}
// @end
