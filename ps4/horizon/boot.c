/* What surrounds the game on the console: its output and its crashes go to a file, and the
 * calls the console refuses that the game cannot start without are answered here.
 * Linked with --wrap of main, sysctl, getcwd, chdir, write, writev, pthread_create,
 * realpath, readlink and futimens (horizon-game's build script). */
#include <stddef.h>
#include <stdint.h>

#define REPORT "/data/horizon_client.txt"
#define HOME "/data/horizon"

/* libkernel and libc */
int open(const char *path, int flags, ...);
long __real_write(int fd, const void *buffer, size_t size);
long __real_writev(int fd, const void *vectors, int count);
int fsync(int fd);
int mkdir(const char *path, unsigned mode);
int setenv(const char *name, const char *value, int overwrite);
int atexit(void (*handler)(void));
int *__error(void);
int snprintf(char *buffer, size_t size, const char *format, ...);
unsigned int sleep(unsigned int seconds);
int sceKernelSendNotificationRequest(int device, const void *request, size_t size, int blocking);
int sceKernelGetModuleList(int *handles, size_t count, size_t *available);
int sceKernelAvailableFlexibleMemorySize(size_t *size);

struct action {
    void (*handler)(int, const uint8_t *, const uint8_t *);
    int flags;
    unsigned mask[4];
};
int sigaction(int signal, const struct action *action, struct action *old);

/* As the PS4's kernel lays it out. */
struct module {
    uint64_t size;
    char name[256];
    struct {
        uint64_t address;
        uint32_t size;
        int protection;
    } segments[4];
    uint32_t segment_count;
    uint8_t fingerprint[20];
};
int sceKernelGetModuleInfo(int handle, struct module *info);

/* What the program prints goes to the report. The console is not trusted to redirect the two
 * standard outputs, so the writes to them are sent there one by one. */
static int report = -1;
long __wrap_write(int fd, const void *buffer, size_t size) {
    return __real_write(fd == 1 || fd == 2 ? report : fd, buffer, size);
}
long __wrap_writev(int fd, const void *vectors, int count) {
    return __real_writev(fd == 1 || fd == 2 ? report : fd, vectors, count);
}

#define say(...)                                                    \
    do {                                                            \
        char line[320];                                             \
        int length = snprintf(line, sizeof line - 1, __VA_ARGS__);  \
        if (length > (int)sizeof line - 2) length = sizeof line - 2; \
        line[length++] = '\n';                                      \
        __real_write(report, line, length);                         \
        fsync(report);                                              \
    } while (0)

static void notify(const char *text) {
    /* OrbisNotificationRequest: eleven integers, a flag, then the message at byte 45. */
    static uint8_t request[0xC30];
    for (int i = 0; i < 4; i++) request[16 + i] = 0xff; /* targetId: whoever is there */
    for (int i = 0; i < 1000 && text[i]; i++) request[45 + i] = text[i];
    sceKernelSendNotificationRequest(0, request, sizeof request, 0);
}

/* Logs `address` as `module+offset`; 0 if it is in no module's code. */
static int locate(const char *label, uint64_t address) {
    static int handles[128];
    static struct module module;
    size_t count = 0;
    if (sceKernelGetModuleList(handles, 128, &count) != 0) return 0;
    for (size_t h = 0; h < count; h++) {
        module.size = sizeof module;
        if (sceKernelGetModuleInfo(handles[h], &module) != 0) continue;
        for (uint32_t s = 0; s < module.segment_count; s++) {
            uint64_t offset = address - module.segments[s].address;
            if ((module.segments[s].protection & 4) && offset < module.segments[s].size) {
                say("  %s %.64s+0x%lx", label, module.name, offset);
                return 1;
            }
        }
    }
    return 0;
}

/* The kernel passes its siginfo_t (address at byte 24) and ucontext_t (registers from 0x40). */
static void crashed(int signal, const uint8_t *information, const uint8_t *context) {
    const uint64_t *registers = (const uint64_t *)(context + 0x40);
    uint64_t rip = registers[20], rsp = registers[23];
    say("CRASH signal %d, address 0x%lx, rip 0x%lx, rsp 0x%lx", signal,
        *(const uint64_t *)(information + 24), rip, rsp);
    locate("at", rip);
    for (int i = 0, found = 0; i < 512 && found < 24; i++)
        found += locate("stack", ((const volatile uint64_t *)rsp)[i]);
    say("CRASH end");
    notify("Horizon : plantage, details dans " REPORT);
    for (;;) sleep(1);
}

static void ended(void) {
    say("boot: the program ends");
    notify("Horizon : le programme s'est arrete, voir " REPORT);
    sleep(5);
}

/* The console neither changes nor reports an application's working directory. The game sets one
 * and builds absolute paths from it, so it is remembered here. Relative paths given to the
 * kernel do not follow it. */
static char directory[1024] = HOME;
int __wrap_chdir(const char *path) {
    size_t at = 0;
    if (path[0] != '/') {
        while (directory[at]) at++;
        directory[at++] = '/';
    }
    for (size_t i = 0; path[i]; i++) {
        if (at >= sizeof directory - 1) {
            *__error() = 63 /* ENAMETOOLONG */;
            return -1;
        }
        directory[at++] = path[i];
    }
    directory[at] = 0;
    return 0;
}
char *__wrap_getcwd(char *buffer, size_t size) {
    size_t length = 0;
    while (directory[length]) length++;
    if (!buffer || size <= length) {
        *__error() = 34 /* ERANGE */;
        return NULL;
    }
    for (size_t i = 0; i <= length; i++) buffer[i] = directory[i];
    return buffer;
}

/* The SDK's `realpath`, `readlink` and `futimens` make Linux system calls, which the console
 * answers with ENOSYS: the game canonicalizes a folder before it reads or writes files in it.
 * The console's folders hold no links, so the path only needs to be made absolute and tidy. */
int stat(const char *path, void *out);
void *malloc(size_t size);
char *__wrap_realpath(const char *path, char *resolved) {
    char full[2048], tidy[1024];
    size_t at = 0, length = 0;
    if (path[0] != '/') {
        while (directory[at]) full[at] = directory[at], at++;
        full[at++] = '/';
    }
    for (size_t i = 0; path[i]; i++) {
        if (at >= sizeof full - 1) goto too_long;
        full[at++] = path[i];
    }
    full[at] = 0;
    for (size_t i = 0; full[i];) {
        while (full[i] == '/') i++;
        size_t end = i;
        while (full[end] && full[end] != '/') end++;
        size_t part = end - i;
        if (part == 2 && full[i] == '.' && full[i + 1] == '.') {
            while (length && tidy[--length] != '/') {}
        } else if (part && !(part == 1 && full[i] == '.')) {
            if (length + part + 2 > sizeof tidy) goto too_long;
            tidy[length++] = '/';
            for (size_t j = i; j < end; j++) tidy[length++] = full[j];
        }
        i = end;
    }
    if (!length) tidy[length++] = '/';
    tidy[length] = 0;
    _Alignas(8) char information[256];
    if (stat(tidy, information) != 0) return NULL;
    if (!resolved) resolved = malloc(length + 1);
    if (resolved)
        for (size_t i = 0; i <= length; i++) resolved[i] = tidy[i];
    return resolved;
too_long:
    *__error() = 63 /* ENAMETOOLONG */;
    return NULL;
}
long __wrap_readlink(const char *path, char *out, size_t size) {
    (void)out, (void)size;
    _Alignas(8) char information[256];
    if (stat(path, information) == 0) *__error() = 22 /* EINVAL: not a link */;
    return -1;
}
int __wrap_futimens(int fd, const void *times) {
    (void)fd, (void)times; /* The file keeps the time it was written. */
    return 0;
}

int __real_sysctl(const int *name, unsigned length, void *old, size_t *old_length, const void *new_, size_t new_length);
int __wrap_sysctl(const int *name, unsigned length, void *old, size_t *old_length, const void *new_, size_t new_length) {
    /* kern.proc.pathname of this process, which `std::env::current_exe` reads. */
    static const char path[] = "/app0/eboot.bin";
    if (length == 4 && name[0] == 1 && name[1] == 14 && name[2] == 12 && name[3] == -1 && old_length) {
        if (old)
            for (size_t i = 0; i < sizeof path && i < *old_length; i++) ((char *)old)[i] = path[i];
        *old_length = sizeof path;
        return 0;
    }
    return __real_sysctl(name, length, old, old_length, new_, new_length);
}

/* The game runs on a thread of its own: the main thread's stack is small. */
int scePthreadAttrInit(void **attributes);
int scePthreadAttrSetstacksize(void **attributes, size_t size);
int scePthreadCreate(void **thread, void **attributes, void *(*start)(void *), void *argument, const char *name);
int scePthreadJoin(void *thread, void **result);

/* A thread that cannot be made says why in the report. */
int pthread_attr_getstacksize(void *const *attributes, size_t *size);
int __real_pthread_create(void **thread, void *const *attributes, void *(*start)(void *), void *argument);
int __wrap_pthread_create(void **thread, void *const *attributes, void *(*start)(void *), void *argument) {
    int result = __real_pthread_create(thread, attributes, start, argument);
    if (result != 0) {
        size_t stack = 0, flexible = 0;
        if (attributes) pthread_attr_getstacksize(attributes, &stack);
        sceKernelAvailableFlexibleMemorySize(&flexible);
        say("boot: no thread (error %d): stack %zu KiB, %zu KiB of flexible memory free", result,
            stack / 1024, flexible / 1024);
    }
    return result;
}

int __real_main(int argc, char **argv);
static struct {
    int argc, code;
    char **argv;
} game;
static void *run_game(void *unused) {
    (void)unused;
    game.code = __real_main(game.argc, game.argv);
    return NULL;
}
int __wrap_main(int argc, char **argv) {
    report = open(REPORT, 0x1 /* O_WRONLY */ | 0x200 /* O_CREAT */ | 0x400 /* O_TRUNC */, 0666);
    say("boot: report open (fd %d)", report);
    notify(report >= 0 ? "Horizon 1 : demarrage" : "Horizon 1 : impossible d'ecrire " REPORT);
    struct action action = {crashed, 0x40 /* SA_SIGINFO */, {0}};
    /* SIGILL, SIGABRT, SIGFPE, SIGBUS, SIGSEGV, SIGSYS. */
    static const int signals[] = {4, 6, 8, 10, 11, 12};
    for (int i = 0; i < 6; i++) sigaction(signals[i], &action, NULL);
    say("boot: crash handler set");
    mkdir(HOME, 0777);
    say("boot: folder ready");
    /* No program can be started on the console: the game then does without what they tell. */
    setenv("HORIZON_NO_COMMAND_PROBES", "1", 1);
    setenv("HOME", HOME, 1);
    setenv("HORIZON_HOME", HOME, 1);
    setenv("RUST_BACKTRACE", "1", 1);
    /* The console takes thread stacks from a small memory. */
    setenv("RUST_MIN_STACK", "1048576", 1);
    size_t flexible = 0;
    sceKernelAvailableFlexibleMemorySize(&flexible);
    say("boot: %zu KiB of flexible memory free", flexible / 1024);
    say("boot: main (argc %d)", argc);
    notify("Horizon 2 : preparation faite");
    atexit(ended);
    game.argc = argc, game.argv = argv;
    void *attributes, *thread;
    scePthreadAttrInit(&attributes);
    scePthreadAttrSetstacksize(&attributes, 4 * 1024 * 1024);
    int started = scePthreadCreate(&thread, &attributes, run_game, NULL, "game");
    if (started == 0)
        notify("Horizon 3 : le jeu tourne"), scePthreadJoin(thread, NULL);
    else
        say("boot: no thread for the game: 0x%x", started);
    int code = game.code;
    say("boot: main returned %d", code);
    return code;
}
