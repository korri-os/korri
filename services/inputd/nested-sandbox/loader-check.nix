{ pkgs, sandbox }:
pkgs.runCommandCC "korri-nested-sandbox-loader-check" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  cat > preload.c <<'C'
  #include <sys/socket.h>
  #include <sys/un.h>
  #include <stddef.h>
  #include <stdlib.h>
  #include <stdio.h>
  #include <string.h>
  #include <unistd.h>
  __attribute__((constructor)) static void probe(void) {
    const char *name = getenv("PROBE_SOCKET");
    const char *result = getenv("PROBE_RESULT");
    if (!name || !result) _exit(90);
    struct sockaddr_un address = {.sun_family = AF_UNIX};
    size_t length = strlen(name);
    if (length + 1 >= sizeof(address.sun_path)) _exit(91);
    memcpy(address.sun_path + 1, name, length);
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    int allowed = connect(fd, (struct sockaddr *)&address,
      offsetof(struct sockaddr_un, sun_path) + 1 + length) == 0;
    FILE *file = fopen(result, "w");
    if (!file) _exit(92);
    fprintf(file, "%d", allowed);
    fclose(file);
    close(fd);
  }
  C
  printf 'int main(void) { return 0; }\n' > payload.c
  $CC -Wall -Wextra -Werror -shared -fPIC preload.c -o preload.so
  $CC -Wall -Wextra -Werror payload.c -o payload
  python3 ${./loader-check.py} ${sandbox}/bin/korri-nested-sandbox "$PWD/payload" "$PWD/preload.so"
  touch "$out"
''
