/* What surrounds the game on the console: its output and its crashes go to a file, and the
 * calls the console refuses that the game cannot start without are answered here.
 * Linked with --wrap of main, sysctl, getcwd, chdir, write, writev, pthread_create,
 * realpath, readlink, futimens, utimensat, getrandom, getaddrinfo, freeaddrinfo,
 * socket, accept4, connect
 * ioctl, fcntl, setsockopt, getsockopt, getpeername, getsockname, poll, send and recv
 * (horizon-game's build script). */
#include <stddef.h>
#include <stdint.h>

#ifndef REPORT
#define REPORT "/data/horizon_client.txt"
#endif
#define HOME "/data/horizon"

/* libkernel and libc */
int open(const char *path, int flags, ...);
long __real_write(int fd, const void *buffer, size_t size);
long __real_writev(int fd, const void *vectors, int count);
int fsync(int fd);
int close(int fd);
long read(int fd, void *buffer, size_t size);
int mkdir(const char *path, unsigned mode);
int setenv(const char *name, const char *value, int overwrite);
int atexit(void (*handler)(void));
int *__error(void);
int sceSystemServiceLoadExec(const char *path, char *const arguments[]);
int snprintf(char *buffer, size_t size, const char *format, ...);
unsigned int sleep(unsigned int seconds);
int sceKernelSendNotificationRequest(int device, const void *request, size_t size, int blocking);
int sceKernelGetModuleList(int *handles, size_t count, size_t *available);
int sceKernelAvailableFlexibleMemorySize(size_t *size);
void ps4_heap_usage(size_t *size, size_t *used, unsigned long *waited); /* shim/heap.c */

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

/* For the Rust side: a message on the console's screen. */
void horizon_notify(const char *text) { notify(text); }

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
    notify("Horizon crashed, details in " REPORT);
    for (;;) sleep(1);
}

static void leave(void);
/* The last thing of a normal end, after main returned or exit() was called. */
static void ended(void) {
    say("boot: the program ends");
    leave();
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
void free(void *pointer);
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
void arc4random_buf(void *out, size_t length);
long __wrap_getrandom(void *out, size_t length, unsigned flags) {
    (void)flags;
    arc4random_buf(out, length);
    return (long)length;
}
int __wrap_utimensat(int directory, const char *path, const void *times, int flags) {
    (void)directory, (void)path, (void)times, (void)flags;
    return 0;
}
int __wrap_futimens(int fd, const void *times) {
    (void)fd, (void)times; /* The file keeps the time it was written. */
    return 0;
}

/* Name resolution. The SDK's `getaddrinfo` reads files and lays its answer out as Linux does;
 * this one asks the system's resolver (libSceNet) and answers as FreeBSD lays it out, which is
 * what `std` reads. IPv4 only. */
int sceNetInit(void);
int sceNetPoolCreate(const char *name, int size, int flags);
int sceNetPoolDestroy(int pool);
int sceNetResolverCreate(const char *name, int pool, int flags);
int sceNetResolverStartNtoa(int resolver, const char *host, void *address, int timeout, int retries, int flags);
int sceNetResolverDestroy(int resolver);

struct address_v4 {
    uint8_t length, family;
    uint8_t port[2];
    uint8_t address[4];
    uint8_t zero[8];
};
struct address_info {
    int flags, family, socket_type, protocol;
    uint32_t address_length;
    char *canonical_name;
    struct address_v4 *address;
    struct address_info *next;
};

/* 1 if `text` is a dotted IPv4 address, written into `out`. */
static int dotted(const char *text, uint8_t out[4]) {
    for (int part = 0; part < 4; part++) {
        unsigned value = 0, digits = 0;
        for (; *text >= '0' && *text <= '9' && digits < 4; text++, digits++)
            value = value * 10 + (unsigned)(*text - '0');
        if (!digits || value > 255 || *text != (part < 3 ? '.' : 0)) return 0;
        text++;
        out[part] = (uint8_t)value;
    }
    return 1;
}

static int resolve(const char *host, uint8_t out[4]) {
    if (dotted(host, out)) return 0;
    sceNetInit(); /* fails harmlessly when already done */
    int pool = sceNetPoolCreate("resolver", 16 * 1024, 0);
    if (pool < 0) return pool;
    int result = sceNetResolverCreate("resolver", pool, 0);
    if (result >= 0) {
        int resolver = result;
        result = sceNetResolverStartNtoa(resolver, host, out, 3 * 1000 * 1000, 3, 0);
        sceNetResolverDestroy(resolver);
    }
    sceNetPoolDestroy(pool);
    return result;
}

int __wrap_getaddrinfo(const char *host, const char *service, const struct address_info *hints,
                       struct address_info **found) {
    uint8_t address[4] = {127, 0, 0, 1};
    unsigned port = 0;
    for (size_t i = 0; service && service[i]; i++) {
        if (service[i] < '0' || service[i] > '9' || port > 65535) return 9 /* EAI_SERVICE */;
        port = port * 10 + (unsigned)(service[i] - '0');
    }
    if (hints && hints->family != 0 && hints->family != 2 /* AF_INET */) return 8 /* EAI_NONAME */;
    if (host) {
        int error = resolve(host, address);
        if (error < 0) {
            say("boot: cannot resolve %.200s: 0x%x", host, error);
            return 8 /* EAI_NONAME */;
        }
    } else if (hints && (hints->flags & 1 /* AI_PASSIVE */)) {
        address[0] = address[3] = 0;
    }
    struct {
        struct address_info info;
        struct address_v4 address;
    } *answer = malloc(sizeof *answer);
    if (!answer) return 6 /* EAI_MEMORY */;
    answer->address = (struct address_v4){sizeof answer->address, 2,
                                          {(uint8_t)(port >> 8), (uint8_t)port},
                                          {address[0], address[1], address[2], address[3]},
                                          {0}};
    int type = hints && hints->socket_type ? hints->socket_type : 1 /* SOCK_STREAM */;
    answer->info = (struct address_info){0, 2, type, type == 2 ? 17 : 6,
                                         sizeof answer->address, NULL, &answer->address, NULL};
    *found = &answer->info;
    return 0;
}

void __wrap_freeaddrinfo(struct address_info *found) {
    while (found) {
        struct address_info *next = found->next;
        free(found);
        found = next;
    }
}

/* The console's kernel predates SOCK_CLOEXEC, SOCK_NONBLOCK and `accept4` (FreeBSD 10). `std`
 * is patched for it; the other libraries that open sockets are answered here. Close-on-exec is
 * dropped: no program is ever started, and the console refuses F_SETFD. */
int __real_socket(int domain, int type, int protocol);
int accept(int socket, void *address, uint32_t *length);
int fcntl(int fd, int command, ...);
#define SOCK_FLAGS 0x30000000 /* CLOEXEC and NONBLOCK */
int setsockopt(int socket, int level, int name, const void *value, uint32_t length);
static void set_nonblocking(int fd, int nonblocking) {
    int value = nonblocking != 0;
    /* The console's own way for sockets (SOL_SOCKET, SO_NBIO). */
    if (setsockopt(fd, 0xffff, 0x1200, &value, sizeof value) == 0) return;
    int error = *__error();
    int flags = fcntl(fd, 3 /* F_GETFL */);
    if (flags >= 0 && fcntl(fd, 4 /* F_SETFL */, value ? flags | 4 : flags & ~4) == 0) return;
    say("boot: cannot set socket %d blocking or not: errors %d, %d", fd, error, *__error());
}
/* `std` switches blocking with `ioctl(FIONBIO)`, which the console seems to refuse. */
int __real_ioctl(int fd, unsigned long request, void *argument);
int __wrap_ioctl(int fd, unsigned long request, void *argument) {
    if (request != 0x8004667eul /* FIONBIO */) return __real_ioctl(fd, request, argument);
    set_nonblocking(fd, *(const int *)argument);
    return 0;
}
int __wrap_socket(int domain, int type, int protocol) {
    int fd = __real_socket(domain, type & ~SOCK_FLAGS, protocol);
    if (fd < 0)
        say("boot: no socket (domain %d, type 0x%x, protocol %d): error %d", domain, type,
            protocol, *__error());
    else if (type & 0x20000000 /* NONBLOCK */)
        set_nonblocking(fd, 1);
    return fd;
}
int __wrap_accept4(int socket, void *address, uint32_t *length, int flags) {
    int fd = accept(socket, address, length);
    /* The new socket takes after the listening one unless told otherwise. */
    if (fd >= 0) set_nonblocking(fd, flags & 0x20000000);
    return fd;
}

/* Says where each connection goes and how it starts, while networking is being worked on. */
int __real_connect(int socket, const void *address, uint32_t length);
int __wrap_connect(int socket, const void *address, uint32_t length) {
    int result = __real_connect(socket, address, length);
    int error = result == 0 ? 0 : *__error();
    const struct address_v4 *to = address;
    if (to->family == 2 /* AF_INET */ && to->address[0] != 127)
        say("boot: connect to %u.%u.%u.%u:%u: %d", to->address[0], to->address[1], to->address[2],
            to->address[3], (unsigned)(to->port[0] << 8 | to->port[1]), error);
    *__error() = error;
    return result;
}

/* While networking is being worked on: names every socket operation that fails, but for the
 * errors that only mean "not yet". Leaves `errno` as it found it. */
static void refused(const char *what, int fd, int detail) {
    static int said;
    int error = *__error();
    if (error != 35 /* EAGAIN */ && error != 36 /* EINPROGRESS */ && error != 4 /* EINTR */ &&
        error != 60 /* ETIMEDOUT */ && said < 60) {
        said++;
        say("boot: %s on %d (0x%x) failed: error %d", what, fd, detail, error);
    }
    *__error() = error;
}

int __real_setsockopt(int socket, int level, int name, const void *value, uint32_t length);
int __wrap_setsockopt(int socket, int level, int name, const void *value, uint32_t length) {
    int result = __real_setsockopt(socket, level, name, value, length);
    if (result == 0) return 0;
    refused("setsockopt", socket, level << 16 | name);
    /* The console's own form of SO_RCVTIMEO and SO_SNDTIMEO: microseconds in an int. */
    if (level == 0xffff && (name == 0x1005 || name == 0x1006) && length == 2 * sizeof(long)) {
        const long *time = value;
        int microseconds = (int)(time[0] * 1000000 + time[1]);
        result = __real_setsockopt(socket, level, name, &microseconds, sizeof microseconds);
        if (result) refused("setsockopt in microseconds", socket, name);
    }
    return result;
}
int __real_getsockopt(int socket, int level, int name, void *value, uint32_t *length);
int __wrap_getsockopt(int socket, int level, int name, void *value, uint32_t *length) {
    int result = __real_getsockopt(socket, level, name, value, length);
    if (result) refused("getsockopt", socket, level << 16 | name);
    return result;
}
int __real_getpeername(int socket, void *address, uint32_t *length);
int __wrap_getpeername(int socket, void *address, uint32_t *length) {
    int result = __real_getpeername(socket, address, length);
    if (result) refused("getpeername", socket, 0);
    return result;
}
int __real_getsockname(int socket, void *address, uint32_t *length);
int __wrap_getsockname(int socket, void *address, uint32_t *length) {
    int result = __real_getsockname(socket, address, length);
    if (result) refused("getsockname", socket, 0);
    return result;
}
int __real_poll(void *fds, unsigned int count, int timeout);
int __wrap_poll(void *fds, unsigned int count, int timeout) {
    int result = __real_poll(fds, count, timeout);
    if (result < 0) refused("poll", (int)count, timeout);
    return result;
}
long __real_send(int socket, const void *data, unsigned long length, int flags);
long __wrap_send(int socket, const void *data, unsigned long length, int flags) {
    long result = __real_send(socket, data, length, flags);
    if (result >= 0) return result;
    refused("send", socket, flags);
    if (*__error() == 22 && flags) result = __real_send(socket, data, length, 0);
    return result;
}
long __real_recv(int socket, void *data, unsigned long length, int flags);
long __wrap_recv(int socket, void *data, unsigned long length, int flags) {
    long result = __real_recv(socket, data, length, flags);
    if (result < 0) refused("recv", socket, flags);
    return result;
}

/* The console's `fcntl` refuses both duplications (`F_DUPFD_CLOEXEC`, which `std` uses on every
 * socket it clones, and `F_DUPFD`) and `F_SETFD` with error 22. `dup` duplicates; close-on-exec
 * means nothing here, no program is ever started. */
int __real_fcntl(int fd, int command, ...);
int dup(int fd);
int __wrap_fcntl(int fd, int command, long argument) {
    if (command == 2 /* F_SETFD */) return 0;
    int result = __real_fcntl(fd, command, argument);
    if (result < 0 && (command == 17 /* F_DUPFD_CLOEXEC */ || command == 0 /* F_DUPFD */)) {
        result = dup(fd);
        if (result < 0) refused("dup", fd, command);
    }
    return result;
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

/* Thread stacks come from the heap (direct memory, gigabytes). The system would take them from
 * flexible memory, a few hundred MiB that the game's threads use up before it has loaded.
 *
 * A stack is never freed: once its thread has ended a while ago, another thread gets it. */
void *memalign(size_t alignment, size_t size);
void free(void *pointer);
int sceKernelMprotect(const void *address, size_t size, int protection);
uint64_t sceKernelGetProcessTime(void);
int pthread_mutex_lock(void **mutex);
int pthread_mutex_unlock(void **mutex);
int pthread_key_create(int *key, void (*destructor)(void *));
int pthread_setspecific(int key, const void *value);
int pthread_attr_init(void **attributes);
int pthread_attr_destroy(void **attributes);
int pthread_attr_getstacksize(void *const *attributes, size_t *size);
int pthread_attr_getstack(void *const *attributes, void **address, size_t *size);
int pthread_attr_setstack(void **attributes, void *address, size_t size);
int pthread_attr_getdetachstate(void *const *attributes, int *state);
int pthread_attr_setdetachstate(void **attributes, int state);
int __real_pthread_create(void **thread, void *const *attributes, void *(*start)(void *), void *argument);

#define GUARD ((size_t)16 * 1024)
#define STACKS 512
static struct stack {
    char *block; /* the guard page, then the stack */
    size_t size;
    uint64_t ended; /* 0 while a thread runs on it */
    void *(*start)(void *);
    void *argument;
} stacks[STACKS];
static void *stacks_lock;
static int stack_key = -1;

static void stack_ended(void *slot) {
    pthread_mutex_lock(&stacks_lock);
    ((struct stack *)slot)->ended = sceKernelGetProcessTime() | 1;
    pthread_mutex_unlock(&stacks_lock);
}

static void *on_stack(void *slot) {
    struct stack *stack = slot;
    pthread_setspecific(stack_key, slot);
    return stack->start(stack->argument);
}

/* A stack of at least `size` bytes, marked as running; null when there is none to be had. */
static struct stack *take_stack(size_t size) {
    struct stack *found = NULL, *unused = NULL;
    pthread_mutex_lock(&stacks_lock);
    if (stack_key < 0 && pthread_key_create(&stack_key, stack_ended) != 0) stack_key = -1;
    uint64_t now = sceKernelGetProcessTime();
    for (int i = 0; stack_key >= 0 && i < STACKS && !found; i++) {
        struct stack *stack = &stacks[i];
        if (!stack->block) {
            if (!unused) unused = stack;
        } else if (stack->ended && now - stack->ended > 1000000 && stack->size >= size &&
                   stack->size <= 2 * size) {
            found = stack;
        }
    }
    if (!found && unused) {
        unused->block = memalign(GUARD, GUARD + size);
        if (unused->block) {
            sceKernelMprotect(unused->block, GUARD, 0); /* an overflow faults here */
            unused->size = size;
            found = unused;
        }
    }
    if (found) found->ended = 0;
    pthread_mutex_unlock(&stacks_lock);
    return found;
}

/* A thread that cannot be made says why in the report. */
int __wrap_pthread_create(void **thread, void *const *attributes, void *(*start)(void *), void *argument) {
    size_t size = 0, given_size = 0;
    void *given = NULL, *own = NULL;
    int detached = 0, result = -1;
    if (attributes) {
        pthread_attr_getstacksize(attributes, &size);
        pthread_attr_getstack(attributes, &given, &given_size);
        pthread_attr_getdetachstate(attributes, &detached);
    }
    if (size < 64 * 1024) size = 2 * 1024 * 1024;
    size = (size + GUARD - 1) & ~(GUARD - 1);
    struct stack *stack = given ? NULL : take_stack(size);
    if (stack && pthread_attr_init(&own) == 0) {
        pthread_attr_setdetachstate(&own, detached);
        stack->start = start;
        stack->argument = argument;
        if (pthread_attr_setstack(&own, stack->block + GUARD, stack->size) == 0)
            result = __real_pthread_create(thread, &own, on_stack, stack);
        pthread_attr_destroy(&own);
    }
    if (stack && result != 0) stack_ended(stack);
    if (result != 0) result = __real_pthread_create(thread, attributes, start, argument);
    if (result != 0) {
        size_t flexible = 0;
        sceKernelAvailableFlexibleMemorySize(&flexible);
        say("boot: no thread (error %d): stack %zu KiB, %zu KiB of flexible memory free", result,
            size / 1024, flexible / 1024);
    }
    return result;
}

/* How this kernel reads the timeout Rust's standard library gives `_umtx_op` (see the std patch):
 * one second from now written as the instant "1 s after boot". FreeBSD 10 returns at once; the
 * PS4's older kernel takes it for a duration and returns a second later. */
int _umtx_op(void *object, int operation, unsigned long value, void *first, void *second);
static void check_timeouts(void) {
    static uint32_t word;
    struct {
        int64_t seconds, nanoseconds;
        uint32_t flags, clock;
    } timeout = {1, 0, 1 /* absolute */, 4 /* monotonic */};
    uint64_t start = sceKernelGetProcessTime();
    _umtx_op(&word, 15 /* wait while a private uint holds */, 0, (void *)sizeof timeout, &timeout);
    say("boot: an absolute timeout 1 s after boot waited %zu ms",
        (size_t)((sceKernelGetProcessTime() - start) / 1000));
}

/* Says for the first minutes that the program still runs: a report whose frames stop while this
 * goes on is a thread that waits, not a console that froze. */
static void *heartbeat(void *unused) {
    (void)unused;
    for (int i = 1; i <= 40; i++) {
        sleep(15);
        size_t flexible = 0;
        sceKernelAvailableFlexibleMemorySize(&flexible);
        size_t heap = 0, used = 0;
        unsigned long waited = 0;
        ps4_heap_usage(&heap, &used, &waited);
        say("boot: %d s, %zu KiB of flexible memory free, heap %zu of %zu MiB used, %lu waits",
            i * 15, flexible / 1024, used >> 20, heap >> 20, waited);
    }
    return NULL;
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
/* Ends the program the console's way: musl's exit is Linux's, and crashed (SIGSYS) with the
 * screen frozen. The game the launcher started goes back to the launcher: its package carries the
 * game as client.bin next to it. */
static void leave(void) {
    const char *next = "exit"; /* the console's menu */
#ifndef IS_LAUNCHER
    int carried = open("/app0/client.bin", 0 /* O_RDONLY */);
    if (carried >= 0) {
        close(carried);
        next = "/app0/eboot.bin";
    }
#endif
    say("boot: leaving for %s", next);
    char *const none[] = {NULL};
    int result = sceSystemServiceLoadExec(next, none);
    say("boot: sceSystemServiceLoadExec = 0x%x", result);
    /* The console replaces or ends the program shortly after. */
    if (result == 0)
        for (;;) sleep(1);
}

long write(int fd, const void *buffer, size_t size);
long lseek(int fd, long offset, int whence);
int ftruncate(int fd, long length);
int unlink(const char *path);
int rename(const char *from, const char *to);
#include "files.h"

#ifdef IS_LAUNCHER
#include "exectest.h"
#endif

/* Settings for tests, edited over FTP: one NAME=value a line in ps4-env.txt, so a driver or
 * game option is tried without a new package. Lines starting with # are left out. */
static void user_environment(void) {
    static char text[2048];
    int in = open(HOME "/ps4-env.txt", 0);
    if (in < 0) return;
    long got = read(in, text, sizeof text - 1);
    close(in);
    if (got <= 0) return;
    text[got] = 0;
    for (char *line = text, *next; *line; line = next) {
        char *end = line, *equals = NULL;
        while (*end && *end != '\n') {
            if (*end == '=' && !equals) equals = end;
            end++;
        }
        next = *end ? end + 1 : end;
        while (end > line && (end[-1] == '\r' || end[-1] == ' ')) end--;
        *end = 0;
        if (*line == '#' || !equals || equals == line || equals >= end) continue;
        *equals = 0;
        setenv(line, equals + 1, 1);
        const char *name = line; /* `say` has a `line` of its own */
        say("boot: ps4-env.txt sets %s=%s", name, equals + 1);
    }
}

int __wrap_main(int argc, char **argv) {
    /* Every start of a program writes a new report: the one before stays beside it. */
    rename(REPORT, REPORT ".old");
    report = open(REPORT, 0x1 /* O_WRONLY */ | 0x200 /* O_CREAT */ | 0x400 /* O_TRUNC */, 0666);
    say("boot: report open (fd %d)", report);
    if (report < 0) notify("Horizon cannot write " REPORT);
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
    /* Without it, the HTTPS clients that read the system's certificates trust none. */
    setenv("SSL_CERT_FILE", "/app0/cacert.pem", 1);
#ifdef IS_LAUNCHER
    /* The Microsoft application of this port, for sign-in with a code. An application ID is not
     * a secret. A fork registers its own. */
    setenv("HORIZON_MSA_CLIENT_ID", "6c68e86d-8b17-496c-b8d2-328a680031e6", 0);
#endif
    setenv("RUST_BACKTRACE", "1", 1);
    user_environment();
    size_t flexible = 0;
    sceKernelAvailableFlexibleMemorySize(&flexible);
    say("boot: %zu KiB of flexible memory free", flexible / 1024);
    say("boot: main (argc %d)", argc);
    atexit(ended);
    say("boot: built " __DATE__ " " __TIME__);
    say("boot: network library 0x%x", sceNetInit());
    check_timeouts();
#ifdef IS_LAUNCHER
    exec_test();
#endif
    void *beating;
    scePthreadCreate(&beating, NULL, heartbeat, NULL, "heartbeat");
    game.argc = argc, game.argv = argv;
    void *attributes, *thread;
    scePthreadAttrInit(&attributes);
    scePthreadAttrSetstacksize(&attributes, 4 * 1024 * 1024);
    int started = scePthreadCreate(&thread, &attributes, run_game, NULL, "game");
    if (started == 0)
        scePthreadJoin(thread, NULL);
    else
        say("boot: no thread for the game: 0x%x", started);
    int code = game.code;
    say("boot: main returned %d", code);
    return code;
}

/* The launcher's trash library (moving a deleted world there) lists the mounts; the console shows
 * a program none. */
int ps4_no_mounts(void *mounts, int flags) {
    (void)mounts;
    (void)flags;
    return 0;
}

/* musl's walk of the program's headers reads what the console does not give a program: it
 * crashed in a backtrace, hiding the error being reported. */
int __wrap_dl_iterate_phdr(void *callback, void *data) {
    (void)callback;
    (void)data;
    return 0;
}

/* The SDK's crt1 takes the arguments and the environment from the stack, as Linux lays them out.
 * A program started by sceSystemServiceLoadExec finds junk there: the game crashed reading an
 * environment variable at address 1, in a constructor, before main. It gets empty lists instead
 * (the console passes programs neither). */
typedef int start_main(int (*)(int, char **, char **), int, char **, void (*)(void),
                       void (*)(void), void (*)(void));
start_main __real___libc_start_main;

int __wrap___libc_start_main(int (*entry)(int, char **, char **), int argc, char **argv,
                             void (*init)(void), void (*fini)(void), void (*ldso)(void)) {
    static char *empty[8]; /* argv's end, the environment's end, the auxiliary vector's end */
    (void)argc;
    (void)argv;
    return __real___libc_start_main(entry, 0, empty, init, fini, ldso);
}

/* The console starts no programs for another one. The launcher asks its desktop for a few (the
 * theme, the installed browsers): refused, where musl's Linux way of starting one crashed. */
int __wrap_posix_spawn(void) { return 78; /* ENOSYS */ }
int __wrap_posix_spawnp(void) { return 78; }
int __wrap_fork(void) {
    *__error() = 78;
    return -1;
}
