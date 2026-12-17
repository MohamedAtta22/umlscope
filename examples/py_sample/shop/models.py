from __future__ import annotations
from abc import ABC, abstractmethod
from dataclasses import dataclass, field
from enum import Enum
from typing import Protocol, Optional


class Status(Enum):
    NEW = 1
    PAID = 2
    SHIPPED = 3


class Priced(Protocol):
    def price(self) -> float: ...


class Entity(ABC):
    """Base of everything persistent."""

    def __init__(self, ident: int):
        self._id = ident

    @property
    def id(self) -> int:
        return self._id

    @abstractmethod
    def describe(self) -> str: ...


class Product(Entity):
    def __init__(self, ident: int, name: str, cost: float):
        super().__init__(ident)
        self.name = name
        self.cost = cost

    def price(self) -> float:
        return self.cost

    def describe(self) -> str:
        return f"{self.name}"


@dataclass
class Line:
    product: Product
    qty: int = 1


class Order(Entity):
    def __init__(self, ident: int, customer: "Customer"):
        super().__init__(ident)
        self.customer = customer
        self.lines: list[Line] = []
        self.status = Status.NEW
        self.history = History()

    def add(self, product: Product, qty: int = 1) -> None:
        self.lines.append(Line(product, qty))

    def describe(self) -> str:
        return "order"


class History:
    def __init__(self):
        self.events: list[str] = []


class Customer:
    def __init__(self, name: str):
        self.name = name
        self.orders: list[Order] = []
        self.favourite: Optional[Product] = None

    def place(self, order: Order) -> Order:
        self.orders.append(order)
        return order
