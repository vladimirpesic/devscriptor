using Paper = Stock.Slip; // [[type_alias Paper; uses Slip]]

namespace Shop
{
    // Which definition a name is of: by the type and the namespace it is in.
    public class Names // [[class Names]]
    {
        public class Row // [[class Row]]
        {
            public int Size() => 1; // [[function Row.Size]]
        }

        public enum Kind { Open, Closed } // [[enum Kind]]

        public int Own(Row row, Kind kind) // [[function Names.Own; uses Row@Names; uses Kind]]
        {
            return row.Size(); // [[calls Row.Size@Names]]
        }

        public int Taken(Paper slip, Stock.Slip.Row row) // [[function Names.Taken; uses Paper; uses Row@Stock]]
        {
            slip.Size(); // [[calls Slip.Size]]
            return row.Size(); // [[calls Row.Size@Stock]]
        }

        public T Generic<T>(T row) where T : Row // [[function Names.Generic; uses Row@Names]]
        {
            return row;
        }
    }
}
