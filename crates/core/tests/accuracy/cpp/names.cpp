// Which definition a name is of: by the namespace and the type it is in.
#include "stock.hpp"

namespace names {

struct Slip { // [[struct Slip]]
    struct Row { // [[struct Row]]
        int size() const { return 1; } // [[function Row.size]]
    };

    int size() const { return 1; } // [[function Slip.size]]
};

int own(const Slip& slip, Slip::Row row) { // [[function own; uses Slip@names; uses Row@names]]
    slip.size(); // [[calls Slip.size@names]]
    return row.size(); // [[calls Row.size@names]]
}

int taken(const stock::Slip& slip) { // [[function taken; uses Slip@stock]]
    return slip.size(); // [[calls Slip.size@stock]]
}

template <typename Slip>
int generic(const Slip& slip) { // [[function generic]]
    return 0;
}

// A template that only its specializations define.
template <typename F>
struct Call; // [[struct Call]]

template <typename F>
struct Unmade;

template <typename R>
struct Call<R()> { // [[struct Call<R()>; uses Call]]
    using Result = R; // [[type_alias Result]]
};

template <typename R, typename A>
struct Call<R(A)> { // [[struct Call<R(A)>; uses Call]]
    using Taken = A; // [[type_alias Taken]]
};

template <typename F>
int called(Call<F> call) { // [[function called; uses Call]]
    return 0;
}

} // namespace names
