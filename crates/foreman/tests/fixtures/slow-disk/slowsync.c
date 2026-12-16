// 模擬「別的程式塞滿磁碟」：只在程式名叫 foreman 的程序裡，每次等磁碟（fsync、fdatasync）多睡一下。
// tests/swap_kill.rs 在設了 FOREMAN_SWAP_KILL_SLOW_DISK 時用 cc 編成共享函式庫，起 `foreman run` 時用 LD_PRELOAD 載入；
// 工人經系統服務起，不帶這些設定。只拖慢 foreman 自己，同一台機器上別的程式（別條線的測試）不受影響。
//
// 環境變數：
//   SLOWSYNC_MIN、SLOWSYNC_MAX  每次多睡幾毫秒（在兩者之間亂數挑）。
//   SLOWSYNC_PERIOD、SLOWSYNC_BURST  每 PERIOD 秒裡只有前 BURST 秒會慢（照牆上時鐘算）；PERIOD 是 0 就一直慢。
//   SLOWSYNC_MARK  第一次真的多睡時建這個檔，測試靠它確認拖慢真的有載入。
// 資料檔放在 /dev/shm（記憶體）上照樣會呼叫 fsync、照樣被拖慢，所以結果不受當下別人寫磁碟影響。
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <stdio.h>

static int on = -1, lo, hi, period, burst, marked;
static unsigned seed;

static int number(const char *name, int fallback) {
  const char *v = getenv(name);
  return v ? atoi(v) : fallback;
}

static void init(void) {
  char name[64] = {0};
  FILE *f = fopen("/proc/self/comm", "r");
  if (f) {
    if (!fgets(name, sizeof name, f)) name[0] = 0;
    fclose(f);
  }
  name[strcspn(name, "\n")] = 0;
  on = strcmp(name, "foreman") == 0;
  lo = number("SLOWSYNC_MIN", 100);
  hi = number("SLOWSYNC_MAX", 300);
  period = number("SLOWSYNC_PERIOD", 0);
  burst = number("SLOWSYNC_BURST", 0);
  seed = (unsigned)getpid();
}

static void mark(void) {
  const char *path = getenv("SLOWSYNC_MARK");
  if (marked || !path) return;
  int fd = open(path, O_CREAT | O_WRONLY, 0644);
  if (fd >= 0) close(fd);
  marked = 1;
}

static void nap(void) {
  if (on < 0) init();
  if (!on) return;
  if (period > 0) {
    struct timespec now;
    clock_gettime(CLOCK_REALTIME, &now);
    if (now.tv_sec % period >= burst) return;
  }
  int ms = lo + (hi > lo ? (int)(rand_r(&seed) % (unsigned)(hi - lo + 1)) : 0);
  struct timespec t = {ms / 1000, (ms % 1000) * 1000000L};
  nanosleep(&t, 0);
  mark();
}

int fsync(int fd) {
  static int (*real)(int);
  if (!real) real = (int (*)(int))dlsym(RTLD_NEXT, "fsync");
  nap();
  return real(fd);
}

int fdatasync(int fd) {
  static int (*real)(int);
  if (!real) real = (int (*)(int))dlsym(RTLD_NEXT, "fdatasync");
  nap();
  return real(fd);
}
