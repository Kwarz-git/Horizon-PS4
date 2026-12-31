/* The process heap. OpenOrbis' malloc asks the kernel for memory with Linux flag values, so it is
 * replaced by dlmalloc over one block of direct memory mapped at the first allocation. */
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
int pthread_mutex_lock(void **mutex);
int pthread_mutex_unlock(void **mutex);

#define MB ((size_t)1024 * 1024)
/* Direct memory left for the GPU driver and the system. */
#define RESERVED (1536 * MB)
#define SMALLEST (256 * MB)
#define LARGEST (3072 * MB)

static void *lock;
static mspace space;
static size_t taken; /* the size of the heap */

static mspace create_heap(void) {
    int64_t total = (int64_t)sceKernelGetDirectMemorySize();
    int64_t physical = 0;
    size_t available = 0;
    if (sceKernelAvailableDirectMemorySize(0, total, 2 * MB, &physical, &available) != 0) return 0;
    size_t wanted = available > RESERVED + SMALLEST ? available - RESERVED : SMALLEST;
    if (wanted > LARGEST) wanted = LARGEST;
    wanted &= ~(2 * MB - 1);
    if (sceKernelAllocateDirectMemory(0, total, wanted, 2 * MB, 0 /* write-back */, &physical) != 0) return 0;
    void *address = 0;
    if (sceKernelMapDirectMemory(&address, wanted, 0x3 /* CPU read and write */, 0, physical, 2 * MB) != 0) return 0;
    taken = wanted;
    return create_mspace_with_base(address, wanted, 0);
}

static mspace enter(void) {
    pthread_mutex_lock(&lock);
    if (!space) space = create_heap();
    return space;
}

static void leave(void) { pthread_mutex_unlock(&lock); }

static void *failed(void) {
    *__error() = ENOMEM;
    return 0;
}

/* For the report (boot.c): the heap's size and how much of it is in use. */
void ps4_heap_usage(size_t *size, size_t *used) {
    mspace heap = enter();
    *size = taken;
    *used = heap ? mspace_mallinfo(heap).uordblks : 0;
    leave();
}

void *memalign(size_t alignment, size_t size) {
    mspace heap = enter();
    void *pointer = heap ? mspace_memalign(heap, alignment, size) : 0;
    leave();
    return pointer ? pointer : failed();
}

void *malloc(size_t size) {
    mspace heap = enter();
    void *pointer = heap ? mspace_malloc(heap, size) : 0;
    leave();
    return pointer ? pointer : failed();
}

void *calloc(size_t count, size_t size) {
    mspace heap = enter();
    void *pointer = heap ? mspace_calloc(heap, count, size) : 0;
    leave();
    return pointer ? pointer : failed();
}

void *realloc(void *old, size_t size) {
    mspace heap = enter();
    void *pointer = heap ? mspace_realloc(heap, old, size) : 0;
    leave();
    return pointer ? pointer : failed();
}

void free(void *pointer) {
    if (!pointer) return;
    mspace heap = enter();
    mspace_free(heap, pointer);
    leave();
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
