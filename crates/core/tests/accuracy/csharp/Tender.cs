namespace Shop.Billing;

public enum Tender // [[enum Tender]]
{
    Cash,
    Card,
}

public class Desk // [[class Desk]]
{
    public void Mark(long amount) { } // [[function Desk.Mark]]

    public void Mark(decimal amount) { } // [[function Desk.Mark]]

    public void Mark(Tender with) { } // [[function Desk.Mark]]

    public void Mark(float amount) { } // [[function Desk.Mark]]

    public void Run() // [[function Desk.Run]]
    {
        Mark(1L); // [[calls Desk.Mark#1]]
        Mark(1.5m); // [[calls Desk.Mark#2]]
        Mark(Tender.Card); // [[calls Desk.Mark#3]]
        Mark(1.5f); // [[calls Desk.Mark#4]]
    }
}
