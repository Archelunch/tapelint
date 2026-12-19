from pydantic import BaseModel, Field


class LedgerStep(BaseModel):
    step: int
    rule: str = Field(description="Policy rule name applied to this event")
    before: int
    op: str
    delta: int
    after: int


class CausalLedger(BaseModel):
    steps: list[LedgerStep]
    final_answer: int


class Address(BaseModel):
    city: str
    country: str
    postal_code: str
    street: str


class LineItem(BaseModel):
    description: str
    quantity: int
    sku: str
    unit_price: float


class InvoiceExtraction(BaseModel):
    check_number: str
    plan_id: str
    work_hours: float
    customer_notes: str
    billing_address: Address
    line_items: list[LineItem]
