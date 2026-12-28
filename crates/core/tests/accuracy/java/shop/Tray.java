package shop;

class Tray { // [[class Tray]]
    void put(Object any) {} // [[function Tray.put]]

    void put(long count) {} // [[function Tray.put]]
}

class DeepTray extends Tray { // [[class DeepTray; extends Tray]]
    void put(String name) {} // [[function DeepTray.put]]

    static void fill(DeepTray tray, Object any, long count, String name) { // [[function DeepTray.fill]]
        tray.put(any); // [[calls Tray.put#1]]
        tray.put(count); // [[calls Tray.put#2]]
        tray.put(name); // [[calls DeepTray.put]]
    }
}
