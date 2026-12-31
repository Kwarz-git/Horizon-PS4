/* File functions that OpenOrbis' C library leaves empty (each fails with ENOSYS), written over the
 * ones the console's kernel library has. Included by boot.c. The console offers no hard link:
 * `link` copies, and still never replaces what is there. The names are wrapped by the linker. Numbers are FreeBSD's. */
#define FILES_AT_FDCWD (-100)

int __wrap_link(const char *from, const char *to) {
    int folder = open(from, 0x20000 /* O_DIRECTORY */);
    if (folder >= 0) {
        close(folder);
        *__error() = 1; /* EPERM, as for a hard link of a folder */
        return -1;
    }
    int in = open(from, 0 /* O_RDONLY */);
    if (in < 0) return -1;
    int out = open(to, 0x1 /* O_WRONLY */ | 0x200 /* O_CREAT */ | 0x800 /* O_EXCL */, 0666);
    if (out < 0) {
        int why = *__error();
        close(in);
        *__error() = why;
        return -1;
    }
    char buffer[16 * 1024];
    long got, why = 0;
    while (why == 0 && (got = read(in, buffer, sizeof buffer)) != 0) {
        if (got < 0) why = *__error();
        for (long done = 0; why == 0 && done < got;) {
            long put = write(out, buffer + done, got - done);
            if (put <= 0) why = put < 0 ? *__error() : 28 /* ENOSPC */;
            else done += put;
        }
    }
    close(in);
    if (close(out) != 0 && why == 0) why = *__error();
    if (why != 0) {
        unlink(to);
        *__error() = (int)why;
        return -1;
    }
    return 0;
}

/* The forms taking a folder's descriptor: only whole paths and the current folder are known. */
static int whole(int folder, const char *path) {
    if (folder == FILES_AT_FDCWD || path[0] == '/') return 1;
    *__error() = 78; /* ENOSYS */
    return 0;
}

int __wrap_linkat(int from_folder, const char *from, int to_folder, const char *to, int flags) {
    (void)flags;
    return whole(from_folder, from) && whole(to_folder, to) ? __wrap_link(from, to) : -1;
}

int __wrap_renameat(int from_folder, const char *from, int to_folder, const char *to) {
    return whole(from_folder, from) && whole(to_folder, to) ? rename(from, to) : -1;
}

/* Returns the error number. */
int __wrap_posix_fallocate(int fd, long offset, long length) {
    if (offset < 0 || length <= 0) return 22; /* EINVAL */
    long at = lseek(fd, 0, 1 /* SEEK_CUR */);
    long size = lseek(fd, 0, 2 /* SEEK_END */);
    if (at < 0 || size < 0) return *__error();
    int why = offset + length > size && ftruncate(fd, offset + length) != 0 ? *__error() : 0;
    lseek(fd, at, 0 /* SEEK_SET */);
    return why;
}
