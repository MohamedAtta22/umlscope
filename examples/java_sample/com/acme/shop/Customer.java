package com.acme.shop;

public class Customer {
    private String name;
    private final Cart cart = new Cart();
    public Cart getCart() { return cart; }
}
