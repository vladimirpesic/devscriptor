// Which definition a name is of: by the scope it is written in and what the
// file imports.
import { Slip as Paper } from "./stock";
import * as stock from "./stock";
import type { Tag } from "./labels";

interface Slip { // [[interface Slip]]
  size: number;
}

function own(slip: Slip): number { // [[function own; uses Slip@names]]
  return slip.size;
}

function taken(slip: Paper): number { // [[function taken; uses Slip@stock]]
  return slip.weigh(); // [[calls Slip.weigh]]
}

function far(slip: stock.Slip, tag: Tag): number { // [[function far; uses Slip@stock; uses Label@labels]]
  return slip.weigh() + tag.length;  // [[calls Slip.weigh]]
}

function local(): number { // [[function local]]
  interface Slip { rows: number } // [[interface Slip]]
  const made: Slip = { rows: 1 }; // [[uses Slip#2@names]]
  return made.rows;
}

function generic<Slip>(slip: Slip): Slip { // [[function generic]]
  return slip;
}
