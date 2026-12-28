using System.Collections.Generic;
using System.Linq;

namespace Shop;

public class Shelf // [[class Shelf]]
{
    private readonly Cart current = new(); // [[calls Cart; constant Shelf.current]]
    private readonly List<Order> waiting = new(); // [[constant Shelf.waiting]]
    private readonly Dictionary<string, Order> named = new(); // [[constant Shelf.named]]
    private Order? last;

    public Cart Picked => current; // [[reads Shelf.current]]

    public Cart Pick() // [[function Shelf.Pick]]
    {
        return current; // [[reads Shelf.current]]
    }

    public void Sweep(params Order[] several) // [[function Shelf.Sweep]]
    {
        current.Validate(); // [[calls Cart.Validate; reads Shelf.current]]
        this.current.Validate(); // [[calls Cart.Validate; reads Shelf.current]]
        waiting[0].Validate(); // [[calls Order.Validate; reads Shelf.waiting]]
        waiting.First().Validate(); // [[calls Order.Validate; reads Shelf.waiting]]
        named["a"].Validate(); // [[calls Order.Validate; reads Shelf.named]]
        last?.Validate(); // [[calls Order.Validate]]
        foreach (var each in waiting) // [[reads Shelf.waiting]]
        {
            each.Validate(); // [[calls Order.Validate]]
        }
        foreach (Order each in several)
        {
            each.Validate(); // [[calls Order.Validate]]
        }
        waiting.ForEach(each => each.Validate()); // [[calls Order.Validate; reads Shelf.waiting]]
        waiting.Any(each => each.Validate()); // [[calls Order.Validate; reads Shelf.waiting]]
        var picked = Pick(); // [[calls Shelf.Pick]]
        picked.Validate(); // [[calls Cart.Validate]]
        Pick().Validate(); // [[calls Shelf.Pick; calls Cart.Validate]]
        Picked.Validate(); // [[calls Cart.Validate]]
        if (named.TryGetValue("a", out var found)) // [[reads Shelf.named]]
        {
            found.Validate(); // [[calls Order.Validate]]
        }
        object any = waiting; // [[reads Shelf.waiting]]
        if (any is Order sure)
        {
            sure.Validate(); // [[calls Order.Validate]]
        }
    }
}
