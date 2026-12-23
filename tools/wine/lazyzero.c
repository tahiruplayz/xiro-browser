// Test-only (Wine) preload: a large zeroing memset leaves pages that already read
// as zero untouched, so fresh anonymous pages stay uncommitted. Wine zero-fills
// its page-protection table for Chromium's ~1.3 TB reservations (~330 MB per
// renderer). Memory contents are identical to a normal memset.
#include <stddef.h>
#include <stdint.h>
static void fill(void *d, int c, size_t n) {
    __asm__ volatile("rep stosb" : "+D"(d), "+c"(n) : "a"(c) : "memory");
}
void *memset(void *dst, int c, size_t n) {
    if (c != 0 || n < 16384) { fill(dst, c, n); return dst; }
    char *p = dst, *end = p + n;
    char *first = (char *)(((uintptr_t)p + 4095) & ~(uintptr_t)4095);
    fill(p, 0, first - p);
    for (p = first; p + 4096 <= end; p += 4096) {
        const volatile uint64_t *w = (const volatile uint64_t *)p;
        size_t i = 0;
        while (i < 512 && w[i] == 0) i++;
        if (i < 512) fill(p, 0, 4096);
    }
    fill(p, 0, end - p);
    return dst;
}
