//! What cross-file resolution needs besides the symbol table: the analysis
//! mode, the result of resolving a name, external symbols and the common
//! built-in names.
//!
//! References are stored with their entities at parse time (`symbol_refs`),
//! and every edge between entities is derived from them by
//! [`crate::graph::resolve`], against the definitions in the database.

use crate::entities::EntityId;
use crate::parser::symbol_table::SymbolEntry;
use std::collections::HashSet;
use std::sync::LazyLock;

/// External symbol information (standard library, built-ins)
#[derive(Debug, Clone)]
pub struct ExternalSymbol {
    /// Symbol name
    pub name: String,
    /// Symbol type (function, class, module, etc.)
    pub symbol_type: String,
    /// Language
    pub language: String,
    /// Documentation/URL
    pub documentation: Option<String>,
}

/// Result of symbol resolution
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolResolution {
    /// Resolved to an entity
    Entity(EntityId),
    /// Several definitions are equally good: the first of them, in a fixed
    /// order, up to the fan-out cap.
    Ambiguous {
        /// The candidates, best first.
        ids: Vec<EntityId>,
        /// How many definitions tied, before the cap.
        total: usize,
    },
    /// External symbol (standard library)
    External {
        /// Module or namespace containing the symbol
        module: String,
        /// Symbol name
        name: String,
    },
    /// Could not be resolved
    Unresolved,
}

impl SymbolResolution {
    /// The resolution to `candidates`, as returned with their untruncated
    /// count by the symbol table; `None` when there are none.
    pub(crate) fn of_candidates(candidates: (Vec<&SymbolEntry>, usize)) -> Option<Self> {
        let (entries, total) = candidates;
        match entries.as_slice() {
            [] => None,
            [only] if total == 1 => Some(Self::Entity(only.id)),
            _ => Some(Self::Ambiguous {
                ids: entries.iter().map(|entry| entry.id).collect(),
                total,
            }),
        }
    }

    /// Check if resolved (either entity or external)
    #[must_use]
    pub fn is_resolved(&self) -> bool {
        !matches!(self, SymbolResolution::Unresolved)
    }

    /// Get entity ID if resolved to entity: for an ambiguous name, the first
    /// candidate.
    #[must_use]
    pub fn entity_id(&self) -> Option<EntityId> {
        self.entity_ids().first().copied()
    }

    /// Every entity it resolved to, best first: one, or the candidates of an
    /// ambiguous name. Empty for an external or unresolved symbol.
    #[must_use]
    pub fn entity_ids(&self) -> &[EntityId] {
        match self {
            SymbolResolution::Entity(id) => std::slice::from_ref(id),
            SymbolResolution::Ambiguous { ids, .. } => ids,
            SymbolResolution::External { .. } | SymbolResolution::Unresolved => &[],
        }
    }

    /// How many definitions the name could mean: 1 when resolved to an
    /// entity, the untruncated count when ambiguous, 0 otherwise.
    #[must_use]
    pub fn candidates(&self) -> usize {
        match self {
            SymbolResolution::Entity(_) => 1,
            SymbolResolution::Ambiguous { total, .. } => *total,
            SymbolResolution::External { .. } | SymbolResolution::Unresolved => 0,
        }
    }
}

/// Cross-file analysis mode: which stored references resolve across files.
/// A reference that does not still links a definition in its own file.
///
/// | Mode | Type uses, supertypes | Calls |
/// |------|-----------------------|-------|
/// | None | No | No |
/// | Light | Yes | No |
/// | Deep | Yes | Yes |
/// | Auto | Adaptive | Adaptive |
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CrossFileMode {
    /// Skip cross-file analysis entirely
    None,
    /// Resolve every reference but calls across files: `Uses`, `Inherits`,
    /// `Implements`
    Light,
    /// Resolve every reference, calls included
    Deep,
    /// `Light` for a project of more than [`CrossFileMode::LIGHT_ABOVE`]
    /// entities, `Deep` otherwise
    Auto,
}

impl CrossFileMode {
    /// The entity count above which `Auto` stands for `Light`.
    pub const LIGHT_ABOVE: usize = 500_000;

    /// The mode this one stands for in a project of `entities` entities:
    /// `Auto` becomes `Light` or `Deep`, any other mode is itself.
    #[must_use]
    pub const fn effective(self, entities: usize) -> Self {
        match self {
            Self::Auto if entities > Self::LIGHT_ABOVE => Self::Light,
            Self::Auto => Self::Deep,
            other => other,
        }
    }
}

/// Static built-in sets, created once at first access.
static PYTHON_BUILTINS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "print",
        "len",
        "range",
        "str",
        "int",
        "float",
        "list",
        "dict",
        "set",
        "tuple",
        "map",
        "filter",
        "zip",
        "enumerate",
        "sum",
        "min",
        "max",
        "abs",
        "round",
        "open",
        "input",
        "isinstance",
        "hasattr",
        "getattr",
        "setattr",
    ])
});

static JS_BUILTINS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "console",
        "log",
        "warn",
        "error",
        "JSON",
        "Math",
        "Object",
        "Array",
        "String",
        "Number",
        "Boolean",
        "Date",
        "Promise",
        "setTimeout",
        "setInterval",
        "document",
        "window",
        "fetch",
        "require",
        "module",
        "exports",
    ])
});

static RUST_BUILTINS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "println", "eprintln", "format", "vec", "Box", "Option", "Result", "String", "Vec",
        "HashMap", "BTreeMap", "Rc", "Arc", "Some", "None", "Ok", "Err", "drop",
    ])
});

/// The macros of Rust's standard library.
const RUST_MACROS: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "cfg",
    "column",
    "compile_error",
    "concat",
    "dbg",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "env",
    "eprint",
    "eprintln",
    "file",
    "format",
    "format_args",
    "include",
    "include_bytes",
    "include_str",
    "line",
    "matches",
    "module_path",
    "option_env",
    "panic",
    "print",
    "println",
    "stringify",
    "thread_local",
    "todo",
    "unimplemented",
    "unreachable",
    "vec",
    "write",
    "writeln",
];

/// Whether `name` is a macro of Rust's standard library. One of a project's
/// own of its name holds in the file that defines it.
pub(crate) fn is_standard_macro(name: &str) -> bool {
    RUST_MACROS.contains(&name)
}

static GO_BUILTINS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "fmt", "Println", "Printf", "Sprint", "len", "cap", "make", "new",
    ])
});

static JAVA_BUILTINS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "System", "out", "println", "String", "Object", "Math", "Integer",
    ])
});

static C_BUILTINS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "printf", "scanf", "malloc", "free", "sizeof", "strlen", "strcpy",
    ])
});

static RUBY_BUILTINS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| HashSet::from(["puts", "print", "p", "require", "include", "extend"]));

static PHP_BUILTINS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "echo", "print", "isset", "unset", "array", "count", "strlen",
    ])
});

/// SQL's aggregate, window and common scalar functions, lower-cased: SQL
/// names are case-blind, `COUNT` as much as `count`.
static SQL_BUILTINS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "count",
        "sum",
        "avg",
        "min",
        "max",
        "row_number",
        "rank",
        "dense_rank",
        "ntile",
        "lag",
        "lead",
        "first_value",
        "last_value",
        "coalesce",
        "nullif",
        "cast",
        "lower",
        "upper",
        "length",
        "substring",
        "trim",
        "round",
        "abs",
        "now",
        "concat",
        "extract",
        "date_trunc",
        "greatest",
        "least",
        "string_agg",
        "array_agg",
        "json_agg",
    ])
});

static COMMON_BUILTINS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| HashSet::from(["assert", "panic", "unwrap", "expect"]));

/// What JavaScript's engines give every file besides [`JS_BUILTINS`], and its test
/// runners every test, by names that a project's own classes, functions and
/// methods have too.
static JS_GLOBALS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "describe",
        "context",
        "suite",
        "it",
        "specify",
        "test",
        "before",
        "beforeAll",
        "beforeEach",
        "after",
        "afterAll",
        "afterEach",
        "setup",
        "teardown",
        "Response",
        "Request",
        "Headers",
        "URL",
        "URLSearchParams",
        "FormData",
        "Blob",
        "File",
        "FileReader",
        "Event",
        "EventTarget",
        "CustomEvent",
        "MessageEvent",
        "ErrorEvent",
        "CloseEvent",
        "AbortController",
        "AbortSignal",
        "WebSocket",
        "Worker",
        "MessageChannel",
        "BroadcastChannel",
        "XMLHttpRequest",
        "Map",
        "Set",
        "WeakMap",
        "WeakSet",
        "WeakRef",
        "FinalizationRegistry",
        "Symbol",
        "Proxy",
        "RegExp",
        "Error",
        "TypeError",
        "RangeError",
        "SyntaxError",
        "ReferenceError",
        "EvalError",
        "URIError",
        "AggregateError",
        "DOMException",
        "Function",
        "BigInt",
        "ArrayBuffer",
        "SharedArrayBuffer",
        "DataView",
        "Int8Array",
        "Uint8Array",
        "Uint8ClampedArray",
        "Int16Array",
        "Uint16Array",
        "Int32Array",
        "Uint32Array",
        "Float32Array",
        "Float64Array",
        "BigInt64Array",
        "BigUint64Array",
        "ReadableStream",
        "WritableStream",
        "TransformStream",
        "CompressionStream",
        "DecompressionStream",
        "TextEncoder",
        "TextDecoder",
        "MutationObserver",
        "IntersectionObserver",
        "ResizeObserver",
        "PerformanceObserver",
        "Image",
        "Audio",
        "Option",
        "Notification",
        "structuredClone",
        "queueMicrotask",
        "clearTimeout",
        "clearInterval",
        "setImmediate",
        "clearImmediate",
        "requestAnimationFrame",
        "cancelAnimationFrame",
        "requestIdleCallback",
        "parseInt",
        "parseFloat",
        "isNaN",
        "isFinite",
        "encodeURIComponent",
        "decodeURIComponent",
        "encodeURI",
        "decodeURI",
        "alert",
        "confirm",
        "prompt",
        "atob",
        "btoa",
        "eval",
        "Buffer",
    ])
});

/// The functions of C's standard library and of POSIX, and the common ones of
/// Linux and the BSDs, besides [`C_BUILTINS`]. A project that defines one does it
/// for a system that lacks it, or for a program of its own.
static C_LIBRARY: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "abort",
        "abs",
        "accept",
        "access",
        "alarm",
        "aligned_alloc",
        "asctime",
        "asprintf",
        "atan",
        "atan2",
        "atexit",
        "atof",
        "atoi",
        "atol",
        "atoll",
        "bcmp",
        "bcopy",
        "bind",
        "bsearch",
        "bzero",
        "calloc",
        "cbrt",
        "ceil",
        "cfgetispeed",
        "cfmakeraw",
        "cfsetispeed",
        "chdir",
        "chmod",
        "chown",
        "chroot",
        "clearenv",
        "clearerr",
        "clock",
        "clock_getres",
        "clock_gettime",
        "clock_settime",
        "close",
        "closedir",
        "closelog",
        "confstr",
        "connect",
        "copysign",
        "cos",
        "cosh",
        "creat",
        "ctime",
        "ctime_r",
        "daemon",
        "difftime",
        "dirfd",
        "div",
        "dlclose",
        "dlerror",
        "dlopen",
        "dlsym",
        "dprintf",
        "dup",
        "dup2",
        "dup3",
        "endgrent",
        "endpwent",
        "epoll_create",
        "epoll_create1",
        "epoll_ctl",
        "epoll_pwait",
        "epoll_wait",
        "err",
        "errx",
        "eventfd",
        "execl",
        "execle",
        "execlp",
        "execv",
        "execve",
        "execvp",
        "execvpe",
        "exit",
        "exp",
        "exp2",
        "explicit_bzero",
        "expm1",
        "fabs",
        "faccessat",
        "fallocate",
        "fchdir",
        "fchmod",
        "fchmodat",
        "fchown",
        "fchownat",
        "fclose",
        "fcntl",
        "fdatasync",
        "fdim",
        "fdopen",
        "fdopendir",
        "feof",
        "ferror",
        "fflush",
        "ffs",
        "fgetc",
        "fgetpos",
        "fgets",
        "fileno",
        "flock",
        "floor",
        "fma",
        "fmax",
        "fmemopen",
        "fmin",
        "fmod",
        "fnmatch",
        "fopen",
        "fork",
        "forkpty",
        "fpathconf",
        "fprintf",
        "fputc",
        "fputs",
        "fread",
        "freeaddrinfo",
        "freeifaddrs",
        "freopen",
        "frexp",
        "fscanf",
        "fseek",
        "fseeko",
        "fsetpos",
        "fstat",
        "fstatat",
        "fstatfs",
        "fsync",
        "ftell",
        "ftello",
        "ftok",
        "ftruncate",
        "ftw",
        "futimens",
        "futimes",
        "fwrite",
        "gai_strerror",
        "getaddrinfo",
        "getc",
        "getchar",
        "getcwd",
        "getdelim",
        "getegid",
        "getentropy",
        "getenv",
        "geteuid",
        "getgid",
        "getgrgid",
        "getgrgid_r",
        "getgrnam",
        "getgrnam_r",
        "getgroups",
        "gethostbyaddr",
        "gethostbyname",
        "gethostname",
        "getifaddrs",
        "getitimer",
        "getline",
        "getloadavg",
        "getlogin",
        "getlogin_r",
        "getnameinfo",
        "getopt",
        "getopt_long",
        "getpagesize",
        "getpeername",
        "getpgid",
        "getpgrp",
        "getpid",
        "getppid",
        "getpriority",
        "getprotobyname",
        "getpwnam",
        "getpwnam_r",
        "getpwuid",
        "getpwuid_r",
        "getrandom",
        "getrlimit",
        "getrusage",
        "gets",
        "getservbyname",
        "getservbyport",
        "getsid",
        "getsockname",
        "getsockopt",
        "gettid",
        "gettimeofday",
        "getuid",
        "getxattr",
        "glob",
        "globfree",
        "gmtime",
        "gmtime_r",
        "grantpt",
        "htonl",
        "htons",
        "hypot",
        "if_indextoname",
        "if_nametoindex",
        "index",
        "inet_addr",
        "inet_aton",
        "inet_ntoa",
        "inet_ntop",
        "inet_pton",
        "initgroups",
        "inotify_add_watch",
        "inotify_init",
        "inotify_init1",
        "inotify_rm_watch",
        "ioctl",
        "isalnum",
        "isalpha",
        "isascii",
        "isatty",
        "isblank",
        "iscntrl",
        "isdigit",
        "isgraph",
        "islower",
        "isprint",
        "ispunct",
        "isspace",
        "isupper",
        "isxdigit",
        "kevent",
        "kill",
        "killpg",
        "kqueue",
        "labs",
        "lchown",
        "ldexp",
        "ldiv",
        "link",
        "linkat",
        "listen",
        "listxattr",
        "llabs",
        "lldiv",
        "llrint",
        "llround",
        "localeconv",
        "localtime",
        "localtime_r",
        "lockf",
        "log",
        "log10",
        "log1p",
        "log2",
        "longjmp",
        "lrint",
        "lround",
        "lseek",
        "lstat",
        "madvise",
        "makecontext",
        "mblen",
        "mbrtowc",
        "mbsrtowcs",
        "mbstowcs",
        "mbtowc",
        "memccpy",
        "memchr",
        "memcmp",
        "memcpy",
        "memfd_create",
        "memmem",
        "memmove",
        "mempcpy",
        "memrchr",
        "memset",
        "mkdir",
        "mkdirat",
        "mkdtemp",
        "mkfifo",
        "mknod",
        "mkostemp",
        "mkstemp",
        "mkstemps",
        "mktemp",
        "mktime",
        "mlock",
        "mlockall",
        "mmap",
        "modf",
        "mount",
        "mprotect",
        "mremap",
        "msgctl",
        "msgget",
        "msgrcv",
        "msgsnd",
        "msync",
        "munlock",
        "munmap",
        "nan",
        "nanosleep",
        "nearbyint",
        "nftw",
        "nice",
        "nl_langinfo",
        "ntohl",
        "ntohs",
        "open",
        "openat",
        "opendir",
        "openlog",
        "openpty",
        "pathconf",
        "pause",
        "pclose",
        "perror",
        "personality",
        "pipe",
        "pipe2",
        "poll",
        "popen",
        "posix_fadvise",
        "posix_fallocate",
        "posix_madvise",
        "posix_memalign",
        "posix_openpt",
        "posix_spawn",
        "posix_spawnp",
        "pow",
        "ppoll",
        "prctl",
        "pread",
        "preadv",
        "pselect",
        "psignal",
        "pthread_atfork",
        "pthread_attr_destroy",
        "pthread_attr_getstacksize",
        "pthread_attr_init",
        "pthread_attr_setdetachstate",
        "pthread_attr_setstacksize",
        "pthread_barrier_destroy",
        "pthread_barrier_init",
        "pthread_barrier_wait",
        "pthread_cancel",
        "pthread_cond_broadcast",
        "pthread_cond_destroy",
        "pthread_cond_init",
        "pthread_cond_signal",
        "pthread_cond_timedwait",
        "pthread_cond_wait",
        "pthread_condattr_destroy",
        "pthread_condattr_init",
        "pthread_condattr_setclock",
        "pthread_create",
        "pthread_detach",
        "pthread_equal",
        "pthread_exit",
        "pthread_getaffinity_np",
        "pthread_getname_np",
        "pthread_getschedparam",
        "pthread_getspecific",
        "pthread_join",
        "pthread_key_create",
        "pthread_key_delete",
        "pthread_kill",
        "pthread_mutex_destroy",
        "pthread_mutex_init",
        "pthread_mutex_lock",
        "pthread_mutex_timedlock",
        "pthread_mutex_trylock",
        "pthread_mutex_unlock",
        "pthread_mutexattr_destroy",
        "pthread_mutexattr_init",
        "pthread_mutexattr_settype",
        "pthread_once",
        "pthread_rwlock_destroy",
        "pthread_rwlock_init",
        "pthread_rwlock_rdlock",
        "pthread_rwlock_tryrdlock",
        "pthread_rwlock_trywrlock",
        "pthread_rwlock_unlock",
        "pthread_rwlock_wrlock",
        "pthread_self",
        "pthread_setaffinity_np",
        "pthread_setname_np",
        "pthread_setschedparam",
        "pthread_setspecific",
        "pthread_sigmask",
        "ptrace",
        "ptsname",
        "putc",
        "putchar",
        "putenv",
        "puts",
        "pwrite",
        "pwritev",
        "qsort",
        "qsort_r",
        "raise",
        "rand",
        "rand_r",
        "random",
        "read",
        "readahead",
        "readdir",
        "readdir_r",
        "readlink",
        "readlinkat",
        "readv",
        "realloc",
        "reallocarray",
        "realpath",
        "reboot",
        "recv",
        "recvfrom",
        "recvmmsg",
        "recvmsg",
        "regcomp",
        "regerror",
        "regexec",
        "regfree",
        "remainder",
        "remove",
        "rename",
        "renameat",
        "rewind",
        "rewinddir",
        "rindex",
        "rint",
        "rmdir",
        "round",
        "sbrk",
        "scandir",
        "sched_get_priority_max",
        "sched_get_priority_min",
        "sched_getaffinity",
        "sched_getcpu",
        "sched_setaffinity",
        "sched_setscheduler",
        "sched_yield",
        "secure_getenv",
        "seekdir",
        "select",
        "sem_close",
        "sem_destroy",
        "sem_getvalue",
        "sem_init",
        "sem_open",
        "sem_post",
        "sem_timedwait",
        "sem_trywait",
        "sem_unlink",
        "sem_wait",
        "semctl",
        "semget",
        "semop",
        "send",
        "sendfile",
        "sendmmsg",
        "sendmsg",
        "sendto",
        "setbuf",
        "setegid",
        "setenv",
        "seteuid",
        "setgid",
        "setgroups",
        "sethostname",
        "setitimer",
        "setjmp",
        "setlocale",
        "setlogmask",
        "setmntent",
        "setpgid",
        "setpriority",
        "setregid",
        "setresgid",
        "setresuid",
        "setreuid",
        "setrlimit",
        "setsid",
        "setsockopt",
        "settimeofday",
        "setuid",
        "setvbuf",
        "setxattr",
        "shm_open",
        "shm_unlink",
        "shmat",
        "shmctl",
        "shmdt",
        "shmget",
        "shutdown",
        "sigaction",
        "sigaddset",
        "sigaltstack",
        "sigdelset",
        "sigemptyset",
        "sigfillset",
        "sigismember",
        "siglongjmp",
        "signal",
        "signalfd",
        "sigpending",
        "sigprocmask",
        "sigqueue",
        "sigsetjmp",
        "sigsuspend",
        "sigtimedwait",
        "sigwait",
        "sigwaitinfo",
        "sin",
        "sinh",
        "sleep",
        "snprintf",
        "socket",
        "socketpair",
        "splice",
        "sprintf",
        "sqrt",
        "srand",
        "srandom",
        "sscanf",
        "stat",
        "statfs",
        "statvfs",
        "stpcpy",
        "stpncpy",
        "strcasecmp",
        "strcasestr",
        "strcat",
        "strchr",
        "strchrnul",
        "strcmp",
        "strcoll",
        "strcspn",
        "strdup",
        "strerror",
        "strerror_r",
        "strftime",
        "strlcat",
        "strlcpy",
        "strncasecmp",
        "strncat",
        "strncmp",
        "strncpy",
        "strndup",
        "strnlen",
        "strpbrk",
        "strptime",
        "strrchr",
        "strsep",
        "strsignal",
        "strspn",
        "strstr",
        "strtod",
        "strtof",
        "strtoimax",
        "strtok",
        "strtok_r",
        "strtol",
        "strtold",
        "strtoll",
        "strtoul",
        "strtoull",
        "strtoumax",
        "strverscmp",
        "strxfrm",
        "swab",
        "symlink",
        "symlinkat",
        "sync",
        "syncfs",
        "syscall",
        "sysconf",
        "sysctl",
        "sysctlbyname",
        "sysinfo",
        "syslog",
        "system",
        "tan",
        "tanh",
        "tcgetattr",
        "tcsendbreak",
        "tcsetattr",
        "tee",
        "telldir",
        "tempnam",
        "tgkill",
        "time",
        "timegm",
        "timer_create",
        "timer_delete",
        "timer_settime",
        "timerfd_create",
        "timerfd_gettime",
        "timerfd_settime",
        "times",
        "tmpfile",
        "tmpnam",
        "tolower",
        "toupper",
        "towlower",
        "towupper",
        "trunc",
        "truncate",
        "ttyname",
        "ttyname_r",
        "tzset",
        "ualarm",
        "umask",
        "umount",
        "umount2",
        "uname",
        "ungetc",
        "unlink",
        "unlinkat",
        "unlockpt",
        "unsetenv",
        "unshare",
        "usleep",
        "utime",
        "utimensat",
        "utimes",
        "va_arg",
        "va_copy",
        "va_end",
        "va_start",
        "vasprintf",
        "vdprintf",
        "vfork",
        "vfprintf",
        "vfscanf",
        "vmsplice",
        "vprintf",
        "vscanf",
        "vsnprintf",
        "vsprintf",
        "vsscanf",
        "vsyslog",
        "wait",
        "wait3",
        "wait4",
        "waitid",
        "waitpid",
        "warn",
        "warnx",
        "wcscat",
        "wcschr",
        "wcscmp",
        "wcscpy",
        "wcslen",
        "wcsncmp",
        "wcsncpy",
        "wcsrchr",
        "wcsrtombs",
        "wcsstr",
        "wcstol",
        "wcstombs",
        "wctomb",
        "wmemcpy",
        "wmemset",
        "write",
        "writev",
    ])
});

/// Whether `name`, called on nothing in a file of `language` that neither
/// defines nor imports it, is what every file has: JavaScript's `new
/// Response()`, whatever the project's own `Response` is, and C's `read()`.
#[must_use]
pub fn is_global(name: &str, language: &str) -> bool {
    match language {
        "javascript" | "typescript" | "tsx" | "vue" | "svelte" => JS_GLOBALS.contains(name),
        "c" => C_LIBRARY.contains(name),
        _ => false,
    }
}

/// Check if a name is a common built-in function of `language`. An empty
/// `language`, or one with no list of its own, is checked against every list.
pub fn is_common_builtin(name: &str, language: &str) -> bool {
    if language.eq_ignore_ascii_case("python") {
        PYTHON_BUILTINS.contains(name)
    } else if language.eq_ignore_ascii_case("javascript")
        || language.eq_ignore_ascii_case("typescript")
        || language.eq_ignore_ascii_case("tsx")
        || language.eq_ignore_ascii_case("vue")
        || language.eq_ignore_ascii_case("svelte")
    {
        JS_BUILTINS.contains(name)
    } else if language.eq_ignore_ascii_case("rust") {
        RUST_BUILTINS.contains(name)
    } else if language.eq_ignore_ascii_case("go") {
        GO_BUILTINS.contains(name)
    } else if language.eq_ignore_ascii_case("java") {
        JAVA_BUILTINS.contains(name)
    } else if language.eq_ignore_ascii_case("c")
        || language.eq_ignore_ascii_case("cpp")
        || language.eq_ignore_ascii_case("c++")
        || language.eq_ignore_ascii_case("cuda")
        || language.eq_ignore_ascii_case("objc")
        || language.eq_ignore_ascii_case("objective_c")
    {
        C_BUILTINS.contains(name)
    } else if language.eq_ignore_ascii_case("ruby") {
        RUBY_BUILTINS.contains(name)
    } else if language.eq_ignore_ascii_case("php") {
        PHP_BUILTINS.contains(name)
    } else if language.eq_ignore_ascii_case("sql") {
        SQL_BUILTINS.contains(name.to_ascii_lowercase().as_str())
    } else {
        // Any language, or one with no list of its own: every list.
        PYTHON_BUILTINS.contains(name)
            || JS_BUILTINS.contains(name)
            || RUST_BUILTINS.contains(name)
            || GO_BUILTINS.contains(name)
            || JAVA_BUILTINS.contains(name)
            || C_BUILTINS.contains(name)
            || RUBY_BUILTINS.contains(name)
            || PHP_BUILTINS.contains(name)
            || COMMON_BUILTINS.contains(name)
    }
}
