/* What `std` built for FreeBSD asks for and the PS4 does not export under that name or shape.
 * The console's kernel is a FreeBSD 9: its structures are the pre-FreeBSD-12 ones. */
#include <stddef.h>
#include <stdint.h>

/* libkernel */
int open(const char *path, int flags, ...);
int close(int fd);
int getdents(int fd, char *buffer, int size);
long read(int fd, void *buffer, size_t size);
int sysctl(const int *name, unsigned int length, void *old, size_t *old_length, const void *new_, size_t new_length);
int stat(const char *path, void *out);
int lstat(const char *path, void *out);
int fstat(int fd, void *out);
void pthread_set_name_np(void *thread, const char *name);
int *__error(void);
void abort(void);
/* libc */
void *malloc(size_t size);
void free(void *pointer);

/* The libc crate links these under their FreeBSD 11 symbol versions. */
int compat_stat(const char *path, void *out) __asm__("stat@FBSD_1.0");
int compat_stat(const char *path, void *out) { return stat(path, out); }
int compat_lstat(const char *path, void *out) __asm__("lstat@FBSD_1.0");
/* The console refuses lstat to applications. Opening without following links gives the same answer:
 * it fails on a symbolic link, so a link is never mistaken for what it points to. */
int compat_lstat(const char *path, void *out) {
    int result = lstat(path, out);
    if (result == 0 || *__error() != 1 /* EPERM */) return result;
    int fd = open(path, 0x100 /* O_NOFOLLOW */ | 0x4 /* O_NONBLOCK */);
    if (fd < 0) return -1;
    result = fstat(fd, out);
    close(fd);
    return result;
}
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

/* The kernel's generator (kern.arandom), else /dev/urandom. libSceRandom is not used: calling it
 * without loading its module first kills the application. */
static int random_from_sysctl(unsigned char *bytes, size_t length) {
    const int name[2] = {1 /* CTL_KERN */, 37 /* KERN_ARND */};
    while (length > 0) {
        size_t got = length < 256 ? length : 256;
        if (sysctl(name, 2, bytes, &got, NULL, 0) != 0 || got == 0) return -1;
        bytes += got;
        length -= got;
    }
    return 0;
}

static int random_from_device(unsigned char *bytes, size_t length) {
    int fd = open("/dev/urandom", 0 /* O_RDONLY */);
    if (fd < 0) return -1;
    while (length > 0) {
        long got = read(fd, bytes, length);
        if (got <= 0) break;
        bytes += got;
        length -= (size_t)got;
    }
    close(fd);
    return length == 0 ? 0 : -1;
}

/* There is no safe way to carry on without randomness. */
void arc4random_buf(void *out, size_t length) {
    if (random_from_sysctl(out, length) != 0 && random_from_device(out, length) != 0) abort();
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

/* The SDK's C and C++ libraries were built with Linux clock numbers, where CLOCK_MONOTONIC is 1.
 * The kernel is FreeBSD's: there it is 4, and 1 is the process' own user time. */
int sceKernelClockGettime(int clock, void *out);
int clock_gettime(int clock, void *out) {
    return sceKernelClockGettime(clock == 1 ? 4 : clock, out) < 0 ? -1 : 0;
}
int __clock_gettime(int clock, void *out) { return clock_gettime(clock, out); }

/* The kernel's pthread_once writes a 16-byte structure; the headers' pthread_once_t is an int. */
int sched_yield(void);
int pthread_once(int *once, void (*init)(void)) {
    int expected = 0;
    if (__atomic_compare_exchange_n(once, &expected, 1, 0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
        init();
        __atomic_store_n(once, 2, __ATOMIC_RELEASE);
    }
    while (__atomic_load_n(once, __ATOMIC_ACQUIRE) != 2)
        sched_yield();
    return 0;
}

/* What the game's dependencies ask for on top of `std`. */
int kevent(int queue, const void *changes, int change_count, void *events, int event_count, const void *timeout);
int compat_kevent(int queue, const void *changes, int change_count, void *events, int event_count,
                  const void *timeout) __asm__("kevent@FBSD_1.0");
int compat_kevent(int queue, const void *changes, int change_count, void *events, int event_count,
                  const void *timeout) {
    return kevent(queue, changes, change_count, events, event_count, timeout);
}

static int unsupported(void) {
    *__error() = 78 /* ENOSYS */;
    return -1;
}

/* Only what needs no directory descriptor: the console exports no *at call. */
int compat_fstatat(int directory, const char *path, void *out, int flags) __asm__("fstatat@FBSD_1.1");
int compat_fstatat(int directory, const char *path, void *out, int flags) {
    if (directory != -100 /* AT_FDCWD */ && path[0] != '/') return unsupported();
    return (flags & 0x200 /* AT_SYMLINK_NOFOLLOW */) ? compat_lstat(path, out) : stat(path, out);
}

int compat_fstatfs(int fd, void *out) __asm__("fstatfs@FBSD_1.0");
int compat_fstatfs(int fd, void *out) {
    (void)fd, (void)out;
    return unsupported();
}
int compat_mknodat(int directory, const char *path, unsigned mode, uint64_t device) __asm__("mknodat@FBSD_1.1");
int compat_mknodat(int directory, const char *path, unsigned mode, uint64_t device) {
    (void)directory, (void)path, (void)mode, (void)device;
    return unsupported();
}
int getpeereid(int socket, unsigned *user, unsigned *group);
int getpeereid(int socket, unsigned *user, unsigned *group) {
    (void)socket, (void)user, (void)group;
    return unsupported();
}
int procctl(int id_type, long id, int command, void *data);
int procctl(int id_type, long id, int command, void *data) {
    (void)id_type, (void)id, (void)command, (void)data;
    return unsupported();
}

/* `uname`: five names, `size` bytes each. */
int __xuname(int size, void *out);
int __xuname(int size, void *out) {
    static const char *const names[5] = {"FreeBSD", "ps4", "9.0", "PlayStation 4", "amd64"};
    if (size <= 0) return unsupported();
    char *field = out;
    for (int i = 0; i < 5; i++, field += size) {
        int length = 0;
        while (names[i][length] && length < size - 1) field[length] = names[i][length], length++;
        field[length] = 0;
    }
    return 0;
}

/* Hooks of the Mesa driver for its host program; a program that wants them defines its own. */
long write(int fd, const void *buffer, size_t size);
__attribute__((weak)) void ps4_boot_trace(const char *line);
/* Not through stdio: the game's build sends what `write` is given to its report. */
__attribute__((weak)) void ps4_boot_trace(const char *line) {
    size_t length = 0;
    while (line[length]) length++;
    write(2, "mesa: ", 6);
    write(2, line, length);
    write(2, "\n", 1);
}
__attribute__((weak)) void ps4_boost_thread(void);
__attribute__((weak)) void ps4_boost_thread(void) {}
