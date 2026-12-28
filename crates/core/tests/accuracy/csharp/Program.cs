using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Shop;

public class Program // [[class Program]]
{
    static string ReadAllText(string name) // [[function Program.ReadAllText]]
    {
        return name;
    }

    static void Run(Cart given, IPayable payable) // [[function Program.Run]]
    {
        Cart.ComputeTotal(Cart.MaxItems); // [[calls Cart.ComputeTotal; reads Cart.MaxItems]]
        var basket = new Cart(); // [[calls Cart]]
        basket.Checkout(); // [[calls Cart.Checkout]]
        given?.Validate(); // [[calls Cart.Validate]]
        Cart.Create().Validate(); // [[calls Cart.Create; calls Cart.Validate]]
        payable.Pay(); // [[calls IPayable.Pay]]
        var names = new List<string>();
        names.Clear();
        names
            .Select(name => name.Trim())
            .Where(name => name.Length > 1)
            .Count();
        File.ReadAllText("a");
        ReadAllText("a"); // [[calls Program.ReadAllText]]
    }
}
