/* What `std` built for FreeBSD asks for and the PS4 does not export under that name or shape.
 * The console's kernel is a FreeBSD 9: its structures are the pre-FreeBSD-12 ones. */
#include <stddef.h>
#include <stdint.h>

/* libkernel */
int open(const char *path, int flags, ...);
int close(int fd);
int getdents(int fd, char *buffer, int size);
int stat(const char *path, void *out);
int lstat(const char *path, void *out);
int fstat(int fd, void *out);
void pthread_set_name_np(void *thread, const char *name);
int *__error(void);
void abort(void);
/* libSceRandom */
int sceRandomGetRandomNumber(void *out, size_t size);
/* libc */
void *malloc(size_t size);
void free(void *pointer);

/* The libc crate links these under their FreeBSD 11 symbol versions. */
int compat_stat(const char *path, void *out) __asm__("stat@FBSD_1.0");
int compat_stat(const char *path, void *out) { return stat(path, out); }
int compat_lstat(const char *path, void *out) __asm__("lstat@FBSD_1.0");
int compat_lstat(const char *path, void *out) { return lstat(path, out); }
int compat_fstat(int fd, void *out) __asm__("fstat@FBSD_1.0");
int compat_fstat(int fd, void *out) { return fstat(fd, out); }

/* Directory streams over the kernel's getdents: OpenOrbis' are musl's, which expect Linux records. */
struct record {
    uint32_t fileno;
    uint16_t length;
    uint8_t type;
    uint8_t name_length;
    char name[256];
};

typedef struct {
    int fd;
    int position;
    int filled;
    _Alignas(8) char buffer[4096];
} DIR;

enum { O_DIRECTORY_FREEBSD = 0x20000 };

DIR *opendir(const char *path) {
    int fd = open(path, O_DIRECTORY_FREEBSD);
    if (fd < 0) return NULL;
    DIR *dir = malloc(sizeof *dir);
    if (!dir) {
        close(fd);
        return NULL;
    }
    dir->fd = fd;
    dir->position = 0;
    dir->filled = 0;
    return dir;
}

struct record *readdir(DIR *dir) {
    for (;;) {
        if (dir->position >= dir->filled) {
            int filled = getdents(dir->fd, dir->buffer, sizeof dir->buffer);
            if (filled <= 0) return NULL; /* end, or an error with errno set */
            dir->filled = filled;
            dir->position = 0;
        }
        struct record *entry = (struct record *)(dir->buffer + dir->position);
        if (entry->length == 0) return NULL;
        dir->position += entry->length;
        if (entry->fileno != 0) return entry; /* 0 marks a removed entry */
    }
}

struct record *compat_readdir(DIR *dir) __asm__("readdir@FBSD_1.0");
struct record *compat_readdir(DIR *dir) { return readdir(dir); }

int dirfd(DIR *dir) { return dir->fd; }

int closedir(DIR *dir) {
    int result = close(dir->fd);
    free(dir);
    return result;
}

/* The system's generator, 64 bytes a call at most. There is no safe way to carry on without it. */
void arc4random_buf(void *out, size_t length) {
    unsigned char *bytes = out;
    while (length > 0) {
        size_t wanted = length < 64 ? length : 64;
        if (sceRandomGetRandomNumber(bytes, wanted) != 0) abort();
        bytes += wanted;
        length -= wanted;
    }
}

int pthread_setname_np(void *thread, const char *name) {
    pthread_set_name_np(thread, name);
    return 0;
}

/* OpenOrbis' libc keeps its errno apart from the kernel's, which is the one `std` reads. */
int *__errno_location(void) { return __error(); }
int *___errno_location(void) { return __error(); }

/* OpenOrbis' libc finds its per-thread data through %fs as on Linux, where the console keeps
 * FreeBSD's thread block: whatever reads it is replaced. `std` formats errors with strerror_r;
 * stdio takes the file locks. */
int strerror_r(int error, char *out, size_t length) {
    char text[32] = "error ";
    int end = 6, value = error < 0 ? 0 : error;
    for (int divisor = 1000000000; divisor > 0; divisor /= 10)
        if (value >= divisor || divisor == 1) text[end++] = (char)('0' + value / divisor % 10);
    if (length == 0) return 34 /* ERANGE */;
    size_t i = 0;
    for (; i < (size_t)end && i + 1 < length; i++) out[i] = text[i];
    out[i] = 0;
    return 0;
}

int __lockfile(void *file) { (void)file; return 0; }
void __unlockfile(void *file) { (void)file; }

char *strerror(int error) {
    static char text[32];
    strerror_r(error, text, sizeof text);
    return text;
}
