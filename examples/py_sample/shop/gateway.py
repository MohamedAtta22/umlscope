from .models import Order, Priced


class Gateway:
    def charge(self, order: Order) -> bool:
        raise NotImplementedError


class CardGateway(Gateway):
    def __init__(self, token: str):
        self.__token = token

    def charge(self, order: Order) -> bool:
        return True


def total(items: list[Priced]) -> float:
    return sum(i.price() for i in items)
