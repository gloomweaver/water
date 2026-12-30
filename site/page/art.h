/* What the page does for art.water: it asks for one picture after another, and shows them. For a picture on the GPU it gets the program
   once, then textures with four numbers for each point, and a list of shapes. */
int art_next(void);
double art_number(int i);
void art_show(const unsigned int *pixels, int width, int height);
int art_gpu(void);
int art_load(const unsigned char *text, int size);
void art_table(int which, const float *numbers, int width, int count);
void art_draw(const float *shapes, int count, double t);
