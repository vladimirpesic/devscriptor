/* sqlite-sync includes the POSIX header `strings.h` for `strcasecmp`. MSVC has no
   such header: its `_stricmp`, which `build.rs` puts in its place, is in `string.h`. */
#include <string.h>
