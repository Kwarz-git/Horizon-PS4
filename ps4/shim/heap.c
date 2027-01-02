/* The process heap. OpenOrbis' malloc asks the kernel for memory with Linux flag values, so it is
 * replaced by dlmalloc over one block of direct memory mapped at the first allocation.
 *
 * The block is cut into arenas, each with its own lock, so the console's cores don't queue for one
 * another: small allocations go to a small arena (a thread starts at its own and takes the next
 * free one), the others and what a full arena can't hold go to the main one. A block's footer
 * names its arena, which is where it is freed or grown. */
#include <stddef.h>
#include <stdint.h>

int *__error(void);
void abort(void);

#define ONLY_MSPACES 1
#define MSPACES 1
#define USE_LOCKS 0 /* one lock of ours below: dlmalloc's own assume musl's pthread sizes */
#define HAVE_MMAP 0
#define HAVE_MREMAP 0
#define HAVE_MORECORE 0
#define FOOTERS 1
#define USE_DEV_RANDOM 0
#define NO_MALLINFO 0
#define NO_MALLOC_STATS 1
#define LACKS_UNISTD_H 1
#define LACKS_SYS_PARAM_H 1
#define LACKS_SYS_MMAN_H 1
#define LACKS_FCNTL_H 1
#define LACKS_TIME_H 1
#define LACKS_ERRNO_H 1
#define LACKS_STDLIB_H 1
#define ENOMEM 12
#define EINVAL 22
#define MALLOC_FAILURE_ACTION *__error() = ENOMEM;
#define malloc_getpagesize ((size_t)16384) /* the PS4's page size */
#define ABORT abort()
#define time(x) 0
#include "../third_party/dlmalloc/malloc.c"

/* libkernel */
size_t sceKernelGetDirectMemorySize(void);
int sceKernelAvailableDirectMemorySize(int64_t start, int64_t end, size_t alignment, int64_t *physical, size_t *size);
int sceKernelAllocateDirectMemory(int64_t start, int64_t end, size_t size, size_t alignment, int type, int64_t *physical);
int sceKernelMapDirectMemory(void **address, size_t size, int protection, int flags, int64_t physical, size_t alignment);
/* FreeBSD's pthread_mutex_t is a pointer, and a null one is the static initialiser. */
#ifndef PS4_HEAP_TEST
typedef void *heap_lock;
#include <sys/types.h> /* pthread_t */
pthread_t pthread_self(void);
int pthread_mutex_lock(heap_lock *mutex);
int pthread_mutex_trylock(heap_lock *mutex);
int pthread_mutex_unlock(heap_lock *mutex);
#else
#include <pthread.h>
typedef pthread_mutex_t heap_lock;
#endif

#define MB ((size_t)1024 * 1024)
/* Direct memory left for the GPU driver and the system. */
#define RESERVED (1536 * MB)
#define SMALLEST (256 * MB)
#define LARGEST (3072 * MB)
/* One small arena a core the game runs on; each takes this share of the block. */
#define SMALL_ARENAS 7
#define SHARE 32
#define SMALL_LIMIT ((size_t)64 * 1024)

struct arena {
    heap_lock lock;
    mspace space;
} __attribute__((aligned(64)));

/* The small ones first, the main one last. */
static struct arena arenas[SMALL_ARENAS + 1];
#define MAIN (&arenas[SMALL_ARENAS])
static int ready;
static size_t taken; /* the size of the heap */
static unsigned long waits; /* allocations and frees that found their arena busy */

static void create_heap(void) {
    int64_t total = (int64_t)sceKernelGetDirectMemorySize();
    int64_t physical = 0;
    size_t available = 0;
    if (sceKernelAvailableDirectMemorySize(0, total, 2 * MB, &physical, &available) != 0) return;
    size_t wanted = available > RESERVED + SMALLEST ? available - RESERVED : SMALLEST;
    if (wanted > LARGEST) wanted = LARGEST;
    wanted &= ~(2 * MB - 1);
    if (sceKernelAllocateDirectMemory(0, total, wanted, 2 * MB, 0 /* write-back */, &physical) != 0) return;
    void *address = 0;
    if (sceKernelMapDirectMemory(&address, wanted, 0x3 /* CPU read and write */, 0, physical, 2 * MB) != 0) return;
    taken = wanted;
    char *next = address;
    size_t slice = (wanted / SHARE) & ~(2 * MB - 1);
    for (int i = 0; i < SMALL_ARENAS; i++, next += slice)
        arenas[i].space = create_mspace_with_base(next, slice, 0);
    MAIN->space = create_mspace_with_base(next, wanted - SMALL_ARENAS * slice, 0);
}

static void start(void) {
    if (__atomic_load_n(&ready, __ATOMIC_ACQUIRE)) return;
    pthread_mutex_lock(&MAIN->lock);
    if (!MAIN->space) {
        create_heap();
        if (MAIN->space) __atomic_store_n(&ready, 1, __ATOMIC_RELEASE);
    }
    pthread_mutex_unlock(&MAIN->lock);
}

static void take(struct arena *arena) {
    if (pthread_mutex_trylock(&arena->lock) == 0) return;
    __atomic_fetch_add(&waits, 1, __ATOMIC_RELAXED);
    pthread_mutex_lock(&arena->lock);
}

static void leave(struct arena *arena) { pthread_mutex_unlock(&arena->lock); }

/* A locked arena for a small allocation: the calling thread's, else the next one that is free. */
static struct arena *small_arena(void) {
    uint64_t own = (uint64_t)(uintptr_t)pthread_self() * 0x9E3779B97F4A7C15u;
    unsigned first = (unsigned)(own >> 40) % SMALL_ARENAS;
    for (unsigned i = 0; i < SMALL_ARENAS; i++) {
        struct arena *arena = &arenas[(first + i) % SMALL_ARENAS];
        if (pthread_mutex_trylock(&arena->lock) == 0) return arena;
    }
    __atomic_fetch_add(&waits, 1, __ATOMIC_RELAXED);
    pthread_mutex_lock(&arenas[first].lock);
    return &arenas[first];
}

static struct arena *arena_of(void *pointer) {
    mstate owner = get_mstate_for(mem2chunk(pointer));
    for (int i = 0; i < SMALL_ARENAS; i++)
        if ((mstate)arenas[i].space == owner) return &arenas[i];
    return MAIN;
}

static void *failed(void) {
    *__error() = ENOMEM;
    return 0;
}

/* For the report (boot.c): the heap's size, how much of it is in use, and how often a thread had
 * to wait for an arena. */
void ps4_heap_usage(size_t *size, size_t *used, unsigned long *waited) {
    start();
    size_t sum = 0;
    for (int i = 0; i <= SMALL_ARENAS && ready; i++) {
        take(&arenas[i]);
        sum += mspace_mallinfo(arenas[i].space).uordblks;
        leave(&arenas[i]);
    }
    *size = taken;
    *used = sum;
    *waited = __atomic_load_n(&waits, __ATOMIC_RELAXED);
}

/* `alignment` 0: none asked. `zero`: cleared, as calloc gives it. */
static void *allocate(size_t alignment, size_t size, int zero) {
    start();
    if (!ready) return failed();
    void *pointer = 0;
    if (size <= SMALL_LIMIT && alignment <= SMALL_LIMIT) {
        struct arena *arena = small_arena();
        pointer = alignment ? mspace_memalign(arena->space, alignment, size)
                            : mspace_malloc(arena->space, size);
        leave(arena);
    }
    if (!pointer) {
        take(MAIN);
        pointer = alignment ? mspace_memalign(MAIN->space, alignment, size)
                            : mspace_malloc(MAIN->space, size);
        leave(MAIN);
    }
    if (!pointer) return failed();
    if (zero) __builtin_memset(pointer, 0, size);
    return pointer;
}

void *memalign(size_t alignment, size_t size) { return allocate(alignment, size, 0); }

void *malloc(size_t size) { return allocate(0, size, 0); }

void *calloc(size_t count, size_t size) {
    size_t bytes;
    if (__builtin_mul_overflow(count, size, &bytes)) return failed();
    return allocate(0, bytes, 1);
}

void free(void *pointer) {
    if (!pointer) return;
    struct arena *arena = arena_of(pointer);
    take(arena);
    mspace_free(arena->space, pointer);
    leave(arena);
}

void *realloc(void *old, size_t size) {
    if (!old) return malloc(size);
    struct arena *arena = arena_of(old);
    void *pointer = 0;
    take(arena);
    size_t had = mspace_usable_size(old);
    /* A block growing large leaves its small arena, so those keep their room. */
    if (arena == MAIN || size <= SMALL_LIMIT) pointer = mspace_realloc(arena->space, old, size);
    leave(arena);
    if (pointer) return pointer;
    if (arena == MAIN) return failed();
    pointer = malloc(size);
    if (!pointer) return 0;
    __builtin_memcpy(pointer, old, had < size ? had : size);
    free(old);
    return pointer;
}

void *aligned_alloc(size_t alignment, size_t size) { return memalign(alignment, size); }

int posix_memalign(void **out, size_t alignment, size_t size) {
    if (alignment < sizeof(void *) || (alignment & (alignment - 1)) != 0) return EINVAL;
    void *pointer = memalign(alignment, size);
    if (!pointer) return ENOMEM;
    *out = pointer;
    return 0;
}

size_t malloc_usable_size(void *pointer) { return mspace_usable_size(pointer); }
