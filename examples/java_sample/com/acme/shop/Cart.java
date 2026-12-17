package com.acme.shop;

import java.util.*;

public class Cart {
    private final Map<Product, Integer> lines = new HashMap<>();
    private Customer owner;

    public void add(Product p, int qty) { lines.merge(p, qty, Integer::sum); }
    public Receipt checkout(PaymentGateway gw) { return gw.charge(owner, total()); }
    double total() { return 0; }
}
