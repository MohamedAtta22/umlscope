package com.acme.shop;

public interface PaymentGateway {
    Receipt charge(Customer who, double amount);
}
