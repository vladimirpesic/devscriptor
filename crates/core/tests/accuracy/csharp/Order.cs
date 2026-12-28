namespace Shop;

public class Order // [[class Order]]
{
    public bool Checkout() // [[function Order.Checkout]]
    {
        return this.Validate(); // [[calls Order.Validate]]
    }

    public bool Validate() // [[function Order.Validate]]
    {
        return true;
    }

    public void Clear() // [[function Order.Clear]]
    {
    }

    public int Count() // [[function Order.Count]]
    {
        return 0;
    }
}
