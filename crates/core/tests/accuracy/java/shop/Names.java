package shop;

import java.util.List;
import stock.Slip;

/** Which definition a name is of: by the type it is in and what is imported. */
public class Names { // [[class Names]]
    static class Row { // [[class Row]]
        int size() { // [[function Row.size]]
            return 1;
        }
    }

    enum Kind { // [[enum Kind]]
        OPEN,
        CLOSED
    }

    interface Rule<Slip> { // [[interface Rule]]
        boolean fits(Slip slip); // [[function Rule.fits]]
    }

    int own(Row row, Kind kind) { // [[function Names.own; uses Row@Names; uses Kind]]
        return row.size(); // [[calls Row.size@Names]]
    }

    int taken(Slip slip, Slip.Row row) { // [[function Names.taken; uses Slip@Slip; uses Row@Slip]]
        slip.size(); // [[calls Slip.size@Slip]]
        return row.size(); // [[calls Row.size@Slip]]
    }

    List<Row> made(Names.Row row) { // [[function Names.made; uses Row@Names]]
        Object given = new Slip.Row(); // [[calls Row@Slip]]
        if (given instanceof Kind) { // [[uses Kind]]
            return null;
        }
        return List.of(new Row()); // [[calls Row@Names]]
    }
}
