using System;
using System.Collections.Generic;

namespace Shop;

public class Till // [[class Till]]
{
    public void Take(Order order) {} // [[function Till.Take]]

    public void Take(Base item) {} // [[function Till.Take]]

    public void Take(string name) {} // [[function Till.Take]]

    public void Take(int count) {} // [[function Till.Take]]

    public void Take(int count, bool now = true) {} // [[function Till.Take]]

    public void Take(string name, bool now) {} // [[function Till.Take]]

    public void Take(List<Order> orders) {} // [[function Till.Take]]

    public void Take(Type kind) {} // [[function Till.Take]]

    public void Open(Cart cart, Order order, string note, int count, List<Order> orders) // [[function Till.Open]]
    {
        Take(order); // [[calls Till.Take#1]]
        Take(cart); // [[calls Till.Take#2]]
        Take(note); // [[calls Till.Take#3]]
        Take("now"); // [[calls Till.Take#3]]
        Take($"now {count}"); // [[calls Till.Take#3]]
        Take(count); // [[calls Till.Take#4]]
        Take(3); // [[calls Till.Take#4]]
        Take(count, now: false); // [[calls Till.Take#5]]
        Take(now: true, name: note); // [[calls Till.Take#6]]
        Take(orders); // [[calls Till.Take#7]]
        Take(typeof(Cart)); // [[calls Till.Take#8]]
        Take(new Order()); // [[calls Till.Take#1; calls Order]]
        Take(Cart.Create()); // [[calls Till.Take#2; calls Cart.Create]]
        Take(orders[0]); // [[calls Till.Take#1]]
    }
}

public static class Tills // [[class Tills]]
{
    public static void Count(this Till till, Order order) {} // [[function Tills.Count]]

    public static void Count(this Till till, string name) {} // [[function Tills.Count]]

    public static void Run(Till till, Order order) // [[function Tills.Run]]
    {
        till.Count(order); // [[calls Tills.Count#1]]
        till.Count("cart"); // [[calls Tills.Count#2]]
    }
}
