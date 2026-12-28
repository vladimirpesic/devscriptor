import { useState } from 'react';
import { Cart } from './cart';
import { Order } from './order';

export interface Props { // [[interface Props]]
  current: Cart;
  waiting: Order[];
  onPick: (it: Order) => void;
}

export function Shelf({ current, waiting, onPick }: Props) { // [[function Shelf]]
  current.validate(); // [[calls Cart.validate]]
  const [last, setLast] = useState<Order | null>(null);
  last?.validate(); // [[calls Order.validate]]
  return (
    <ul>
      {waiting.map((each) => <Row it={each} ok={each.validate()} />)} {/* [[calls Order.validate; calls Row]] */}
    </ul>
  );
}

function Row(props: { it: Order; ok: boolean }) { // [[function Row]]
  return <li>{props.it.validate()}</li>; // [[calls Order.validate]]
}
