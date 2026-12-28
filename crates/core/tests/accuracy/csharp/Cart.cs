namespace Shop;

public interface IPayable // [[interface IPayable]]
{
    int Pay(); // [[function IPayable.Pay]]
}

public class Base // [[class Base]]
{
    protected string Describe() // [[function Base.Describe]]
    {
        return "base";
    }
}

public class Cart : Base, IPayable // [[class Cart; extends Base; implements IPayable]]
{
    public const int MaxItems = 10; // [[constant Cart.MaxItems]]

    public static int ComputeTotal(int count) // [[function Cart.ComputeTotal]]
    {
        return count + MaxItems; // [[reads Cart.MaxItems]]
    }

    public static Cart Create() // [[function Cart.Create]]
    {
        return new Cart(); // [[calls Cart]]
    }

    public string Checkout() // [[function Cart.Checkout]]
    {
        this.Validate(); // [[calls Cart.Validate]]
        Pay(); // [[calls Cart.Pay]]
        return Describe(); // [[calls Base.Describe]]
    }

    public bool Validate() // [[function Cart.Validate]]
    {
        return true;
    }

    public int Pay() // [[function Cart.Pay]]
    {
        return 1;
    }
}
