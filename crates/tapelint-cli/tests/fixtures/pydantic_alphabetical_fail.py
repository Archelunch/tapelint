from pydantic import BaseModel, Field
import dspy


class LedgerStep(BaseModel):
    after: int
    before: int
    delta: int
    op: str
    rule: str = Field(max_length=32, description="Applied policy rule")
    step: int


class AlphabeticalLedger(BaseModel):
    """Apply policy rules strictly."""

    final_answer: int
    steps: list[LedgerStep]


class PolicyAuditSignature(dspy.Signature):
    """Compute final balance from events."""

    events: str = dspy.InputField(desc="Transaction ledger")
    final_answer: int = dspy.OutputField(desc="Exact integer balance")
    reasoning: str = dspy.OutputField(desc="Step-by-step derivation")
