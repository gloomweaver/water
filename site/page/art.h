/* What the page does for art.water: it asks for one picture after another, and shows them. For pictures on the GPU it gets a program for
   each way to reach one, then textures with four numbers for each point, and a list of shapes. It also
   learns how many particles the liquid has. */
int art_next(void);
double art_number(int i);
void art_show(const unsigned int *pixels, int width, int height);
int art_by(void);
void art_load(int by, const unsigned char *text, int size);
void art_table(int which, const float *numbers, int width, int count);
void art_tell(int count);
void art_draw(const float *shapes, int count, double t);
