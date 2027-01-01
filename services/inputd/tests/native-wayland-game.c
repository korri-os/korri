#include <SDL3/SDL.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    if (!SDL_Init(SDL_INIT_VIDEO)) {
        fprintf(stderr, "SDL_Init: %s\n", SDL_GetError());
        return 1;
    }
    SDL_Window *w = SDL_CreateWindow("touch-proof", 780, 570, SDL_WINDOW_FULLSCREEN);
    if (!w || !SDL_FillSurfaceRect(SDL_GetWindowSurface(w), NULL, 0x666666) || !SDL_UpdateWindowSurface(w)) {
        fprintf(stderr, "SDL window: %s\n", SDL_GetError());
        return 2;
    }
    printf("SDL ready version=%d driver=%s pid=%ld uid=%ld\n", SDL_GetVersion(), SDL_GetCurrentVideoDriver(), (long)getpid(), (long)getuid());
    if (getenv("KORRI_PROBE_ONCE")) return 0;
    SDL_Event e;
    unsigned frame = 0;
    for (;;) {
        if (!SDL_WaitEventTimeout(&e, 250)) {
            if (!SDL_FillSurfaceRect(SDL_GetWindowSurface(w), NULL, 0x666666 ^ (frame & 1)) || !SDL_UpdateWindowSurface(w)) return 3;
            printf("frame=%u\n", ++frame);
            continue;
        }
        const char *name = NULL;
        switch (e.type) {
        case SDL_EVENT_FINGER_DOWN: name = "FINGER_DOWN"; break;
        case SDL_EVENT_FINGER_MOTION: name = "FINGER_MOTION"; break;
        case SDL_EVENT_FINGER_UP: name = "FINGER_UP"; break;
        case SDL_EVENT_FINGER_CANCELED: name = "FINGER_CANCELED"; break;
        case SDL_EVENT_MOUSE_BUTTON_DOWN: puts("MOUSE_BUTTON_DOWN"); break;
        case SDL_EVENT_MOUSE_BUTTON_UP: puts("MOUSE_BUTTON_UP"); break;
        case SDL_EVENT_QUIT: return 0;
        }
        if (name) printf("%s finger=%lld\n", name, (long long)e.tfinger.fingerID);
    }
    return 3;
}
