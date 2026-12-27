/* Minimal real Flatpak payload: persist/read a version marker in app data. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#ifndef VERSION
#define VERSION "v1"
#endif
int main(int argc, char **argv) {
    if (argc == 3 && !strcmp(argv[1], "read")) {
        char contents[256];
        FILE *f = fopen(argv[2], "r");
        if (!f) { perror("read document"); return 5; }
        if (!fgets(contents, sizeof(contents), f)) { fclose(f); return 6; }
        fclose(f); printf("document=%s", contents); return 0;
    }
    const char *data = getenv("XDG_DATA_HOME");
    if (!data) return 2;
    char path[4096];
    int n = snprintf(path, sizeof(path), "%s/proof.txt", data);
    if (n < 0 || (size_t)n >= sizeof(path)) return 2;
    if (argc > 1 && !strcmp(argv[1], "write")) {
        mkdir(data, 0700);
        FILE *f = fopen(path, "w"); if (!f) { perror("write"); return 3; }
        fprintf(f, "%s\n", VERSION); if (fclose(f)) return 3;
    }
    char marker[64] = "absent";
    FILE *f = fopen(path, "r");
    if (f) { if (!fgets(marker, sizeof(marker), f)) return 4; fclose(f); marker[strcspn(marker, "\n")] = 0; }
    printf("version=%s marker=%s uid=%u\n", VERSION, marker, (unsigned)getuid());
    return 0;
}
