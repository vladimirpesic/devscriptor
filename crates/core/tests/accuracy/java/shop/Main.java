package shop;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

public class Main { // [[class Main]]
    static String readString(String name) { // [[function Main.readString]]
        return name;
    }

    static void run(Cart given, Payable payable) throws Exception { // [[function Main.run]]
        Cart.computeTotal(Cart.MAX_ITEMS); // [[calls Cart.computeTotal; reads Cart.MAX_ITEMS]]
        Cart basket = new Cart(); // [[calls Cart]]
        basket.checkout(); // [[calls Cart.checkout]]
        given.validate(); // [[calls Cart.validate]]
        Cart.create().validate(); // [[calls Cart.create; calls Cart.validate]]
        payable.pay(); // [[calls Payable.pay]]
        List<String> names = new ArrayList<>();
        names.clear();
        names.stream()
            .map(name -> name.trim())
            .filter(name -> !name.isEmpty())
            .count();
        Files.readString(Path.of("a"));
        readString("a"); // [[calls Main.readString]]
    }
}
