/* Can the launcher run code it wrote after it started? Native mods installed afterwards need it.
 * Each way is tried once in the console's life, marked before it runs: a fault ends the launcher
 * once, and the next start goes on to the other way. Included by boot.c. */
#define EXEC_MARK HOME "/exec-test.txt"
int sceKernelMmap(void *at, size_t length, int protection, int flags, int fd, long offset, void **out);
int sceKernelMprotect(const void *at, size_t length, int protection);
int sceKernelDlsym(int module, const char *name, void **address);
long read(int fd, void *buffer, size_t size);

static const unsigned char exec_answer[] = {0xb8, 42, 0, 0, 0, 0xc3}; /* return 42 */

static void exec_mark(char way) {
    int fd = open(EXEC_MARK, 0x1 | 0x200 | 0x400, 0666);
    if (fd < 0) return;
    __real_write(fd, &way, 1);
    fsync(fd);
    close(fd);
}

static void exec_test(void) {
    char tried = '0';
    int fd = open(EXEC_MARK, 0);
    if (fd >= 0) {
        read(fd, &tried, 1);
        close(fd);
    }
    if (tried < '1') {
        exec_mark('1');
        void *page = NULL;
        int why = sceKernelMmap(NULL, 0x4000, 0x3, 0x1002 /* anonymous, private */, -1, 0, &page);
        say("exec-test 1: map 0x%x", why);
        if (why == 0) {
            for (size_t i = 0; i < sizeof exec_answer; i++) ((unsigned char *)page)[i] = exec_answer[i];
            why = sceKernelMprotect(page, 0x4000, 0x5 /* read, execute */);
            say("exec-test 1: protect 0x%x", why);
            if (why == 0) say("exec-test 1: the code answered %d", ((int (*)(void))page)());
        }
    }
    if (tried < '2') {
        exec_mark('2');
        int shared = -1;
        void *page = NULL;
        /* The stub libraries don't list these two: asked of each loaded module. */
        int (*create)(const char *, size_t, int, int *) = NULL;
        int (*map)(int, int, void **) = NULL;
        int modules[256];
        size_t count = 0;
        sceKernelGetModuleList(modules, 256, &count);
        for (size_t i = 0; i < count && (!create || !map); i++) {
            sceKernelDlsym(modules[i], "sceKernelJitCreateSharedMemory", (void **)&create);
            sceKernelDlsym(modules[i], "sceKernelJitMapSharedMemory", (void **)&map);
        }
        int why = create && map ? create("exec-test", 0x4000, 0x7, &shared) : -1;
        say("exec-test 2: shared memory 0x%x", why);
        if (why == 0) {
            why = map(shared, 0x7, &page);
            say("exec-test 2: map 0x%x", why);
        }
        if (why == 0) {
            for (size_t i = 0; i < sizeof exec_answer; i++) ((unsigned char *)page)[i] = exec_answer[i];
            say("exec-test 2: the code answered %d", ((int (*)(void))page)());
        }
    }
}
