# CUSP Intent-Based Liquidation README

Status: target design for implementation  
Date: 2026-05-22  
Supersedes: liquidation mechanics in `docs/CUSP_V1_1_ARCHITECTURE_ADR.md`

## Summary

CUSP liquidation should be designed as an intent-based RFQ settlement layer for prediction-market collateral.

The protocol does not assume outcome tokens can always be sold through a clean oracle or deep orderbook. When a loan becomes unsafe, CUSP creates a liquidation intent:

```text
Repay this debt.
Respect these constraints.
Take this outcome-token risk.
Settle atomically.
```

Verified liquidators quote USDC repayment amounts for the collateral lot. CUSP selects the best valid quote, settles USDC into the protocol first, repays the pool, routes the protocol fee to insurance, returns surplus to the borrower, and releases the outcome tokens to the winning liquidator.

The backend may coordinate discovery, quoting, and transaction submission. The on-chain program must enforce custody and settlement rules. The backend must never manually release collateral outside the protocol settlement path.

## Why RFQ Liquidation

Prediction-market collateral behaves differently from normal spot collateral:

- Liquidity can be thin or discontinuous.
- Value can jump at event resolution.
- Last traded price can be stale or manipulable.
- Orderbook depth may disappear during news events.
- Markets can have eligibility, KYC, expiry, or redemption constraints.
- A fair liquidation price depends on who can actually hold, hedge, redeem, or exit the outcome token.

For CUSP, the right abstraction is:

```text
Liquidation = protocol-generated intent
Liquidators / solvers compete to fulfill it
CUSP settles only if the rules are satisfied
```

This is stronger than blindly selling collateral against a weak price feed, and safer than operator-controlled manual transfers.

## Current Repo Fit

The repo already contains the right early building blocks:

- `apps/api/src/services/outcome-lending.service.ts` computes live loan health and can queue liquidation events.
- `supabase/migrations/007_mainnet_outcome_lending.sql` defines `collateral_lots`, `outcome_loans`, and `liquidation_events`.
- `programs/cusp-outcome-escrow` holds outcome collateral behind admin and liquidation authority roles.
- `programs/cusp-leverage` has basic liquidation state transition logic for leveraged positions.
- The current root README describes liquidation as operator-controlled until a verified oracle/execution path exists.

This document is additive. It defines the target liquidation architecture without breaking the current app, API, or program behavior.

## Liquidation Flow

### MVP flow

Use this for the first implementation.

```text
1. Keeper checks active outcome loans.
2. Health factor drops below 1, loan expires, or market is halted.
3. Backend creates a liquidation intent from the loan and collateral lot.
4. CUSP backstop wallet or trusted liquidator reviews the lot.
5. Liquidator submits a signed quote.
6. Backend selects the best valid quote.
7. Settlement transaction moves USDC into CUSP first.
8. Pool debt and interest are repaid.
9. Protocol liquidation fee goes to insurance reserve.
10. Borrower surplus is returned.
11. Outcome collateral is released to the liquidator.
12. Loan, collateral lot, and intent are finalized.
```

### Scaled flow

Use this after the backstop path is reliable.

```text
1. Keeper creates public or permissioned liquidation intent.
2. Verified liquidators subscribe by API, dashboard, or websocket.
3. Liquidators submit signed quotes with expiry and nonce.
4. Backend ranks valid quotes by net USDC recovery.
5. Winning quote is submitted for on-chain settlement.
6. If the winner fails to pay before deadline, fallback to the next quote.
7. Repeated failed winners are rate-limited, banned, or bond-slashable.
```

## Liquidation Modes

### 1. Partial liquidation

Best for healthier, smaller, and more liquid markets.

```text
Liquidator repays part of debt.
Liquidator receives proportional collateral plus configured incentive.
Borrower keeps remaining collateral and debt if the position is restored above safety threshold.
```

Default requirements:

- Only use when orderbook depth is strong enough to justify partial execution.
- Never leave the borrower below the target post-liquidation health factor.
- Cap borrower penalty with a max liquidation penalty parameter.

### 2. RFQ full-lot liquidation

Best for thin, risky, large, ambiguous, or near-expiry positions.

```text
CUSP asks liquidators to quote for the entire collateral lot.
Best valid USDC bid wins.
Pool is repaid first.
Protocol fee goes to insurance.
Surplus goes back to borrower.
Liquidator receives the full outcome-token lot.
```

Default requirements:

- Use when orderbook depth is unreliable or partial liquidation cannot restore safety.
- Require borrower surplus return.
- Require a minimum acceptable USDC amount.
- For larger lots, require at least two valid quotes or a CUSP backstop quote.

### 3. CUSP backstop liquidation

Best for MVP and emergency cases.

```text
CUSP-operated verified wallet acts as first liquidator.
It repays the debt.
It receives the collateral.
It exits, hedges, or redeems later.
```

Default requirements:

- Keep backstop accounting separate from protocol revenue.
- Treat backstop inventory as risk inventory, not profit.
- Record every backstop fill as a liquidation quote and settlement.

## Intent Shape

Each liquidation intent should be auditable and deterministic enough that liquidators can price it without asking the operator for hidden context.

Required fields:

```ts
export type LiquidationMode = "partial" | "rfq_full_lot" | "backstop";

export type LiquidationIntentStatus =
  | "queued"
  | "quoting"
  | "quote_selected"
  | "settling"
  | "settled"
  | "expired"
  | "failed"
  | "cancelled";

export interface LiquidationIntent {
  id: string;
  outcomeLoanId: string;
  collateralLotId: string;
  borrower: string;
  marketTicker: string;
  collateralMint: string;
  side: "YES" | "NO";
  collateralAmount: string;
  debtAmountUsdc: string;
  accruedInterestUsdc: string;
  minimumRepaymentUsdc: string;
  protocolFeeUsdc: string;
  borrowerSurplusRule: "return_all_after_debt_interest_and_fee";
  quoteExpirySeconds: number;
  settlementDeadline: string;
  liquidationMode: LiquidationMode;
  allowedLiquidators: "verified_only" | "backstop_only" | "permissionless_verified";
  maxHaircutBps: number;
  marketExpiry: string | null;
  oracleTimestamp: string | null;
  riskTier: "low" | "medium" | "high" | "ineligible";
  healthFactor: number | null;
  triggerReason: "ltv_breach" | "expiry" | "market_halt" | "manual_risk_off";
  status: LiquidationIntentStatus;
}
```

Quote shape:

```ts
export type LiquidationQuoteStatus =
  | "submitted"
  | "valid"
  | "selected"
  | "expired"
  | "rejected"
  | "failed_to_settle"
  | "settled";

export interface LiquidationQuote {
  id: string;
  intentId: string;
  liquidator: string;
  repaymentAmountUsdc: string;
  protocolFeeUsdc: string;
  expiresAt: string;
  nonce: string;
  signature: string;
  status: LiquidationQuoteStatus;
  submittedAt: string;
}
```

## Database Plan

Keep `liquidation_events` as the compatibility queue at first. Add richer RFQ tables once the API is ready.

### `liquidators`

Purpose: permission and reputation registry.

Required columns:

- `id uuid primary key`
- `wallet_address text unique not null`
- `display_name text`
- `verification_status text`
- `max_quote_usdc numeric`
- `bond_amount_usdc numeric`
- `failed_settlement_count int`
- `metadata jsonb`
- timestamps

Allowed `verification_status` values:

```text
pending
verified
suspended
banned
backstop
```

### `liquidation_intents`

Purpose: canonical RFQ object.

Required columns:

- `id uuid primary key`
- `liquidation_event_id uuid`
- `outcome_loan_id uuid not null`
- `collateral_lot_id uuid not null`
- `mode text not null`
- `status text not null`
- `trigger_reason text not null`
- `borrower_wallet text not null`
- `market_ticker text not null`
- `collateral_mint text not null`
- `side text not null`
- `collateral_amount numeric not null`
- `debt_amount_usdc numeric not null`
- `accrued_interest_usdc numeric not null`
- `minimum_repayment_usdc numeric not null`
- `protocol_fee_usdc numeric not null`
- `quote_expires_at timestamptz not null`
- `settlement_deadline timestamptz not null`
- `selected_quote_id uuid`
- `metadata jsonb`
- timestamps

### `liquidation_quotes`

Purpose: signed bids from verified liquidators.

Required columns:

- `id uuid primary key`
- `intent_id uuid not null`
- `liquidator_id uuid not null`
- `liquidator_wallet text not null`
- `repayment_amount_usdc numeric not null`
- `protocol_fee_usdc numeric not null`
- `expires_at timestamptz not null`
- `nonce text not null`
- `signature text not null`
- `status text not null`
- `metadata jsonb`
- timestamps

Unique constraint:

```sql
unique (intent_id, liquidator_wallet, nonce)
```

### `liquidation_settlements`

Purpose: final accounting record.

Required columns:

- `id uuid primary key`
- `intent_id uuid not null`
- `quote_id uuid not null`
- `settlement_tx_signature text`
- `repaid_principal_usdc numeric not null`
- `repaid_interest_usdc numeric not null`
- `protocol_fee_usdc numeric not null`
- `borrower_surplus_usdc numeric not null`
- `shortfall_usdc numeric not null`
- `collateral_released_amount numeric not null`
- `status text not null`
- `metadata jsonb`
- timestamps

## Backend/API Plan

### Keeper

Extend the existing outcome-loan health crank:

```text
POST /api/crank/outcome-loan-liquidations
```

Behavior:

- Continue computing live health from orderbook depth and risk haircuts.
- When a loan should liquidate, create or reuse a liquidation event.
- Create a liquidation intent if one does not already exist for the active event.
- Move `outcome_loans.status` to `liquidating`.
- Move the intent to `quoting`.

### Endpoints

#### `GET /api/liquidations/intents`

Returns active intents visible to the requesting liquidator.

Filters:

- `status`
- `market_ticker`
- `risk_tier`
- `min_debt_usdc`
- `max_debt_usdc`

Default: only return quoteable intents for verified liquidators.

#### `POST /api/liquidations/intents/:id/quotes`

Submits a quote.

Validation:

- Intent status is `quoting`.
- Liquidator is verified, backstop, or otherwise allowed by intent policy.
- Quote expiry is before or equal to intent quote deadline.
- Repayment is at least `minimum_repayment_usdc`.
- Nonce has not been used for this intent and liquidator.
- Signature matches liquidator wallet and canonical quote payload.

#### `POST /api/liquidations/intents/:id/select`

Selects the best valid quote.

Rules:

- Rank by highest `repayment_amount_usdc`.
- Ignore expired, unverified, duplicate, or under-minimum quotes.
- For large lots, require multiple valid quotes unless the selected quote is the CUSP backstop.
- Store selected quote and move intent to `quote_selected`.

#### `POST /api/liquidations/intents/:id/settle`

Builds or submits the settlement transaction.

Rules:

- Selected quote must still be valid.
- USDC must move into protocol custody first.
- Debt and interest are repaid before any collateral moves.
- Protocol fee routes to insurance reserve.
- Surplus routes to borrower.
- Collateral routes to selected liquidator only after accounting passes.
- If settlement fails before deadline, mark quote `failed_to_settle` and try next quote.

## On-Chain Settlement Target

The backend can coordinate RFQ, but contracts enforce settlement.

Production settlement should have an instruction equivalent to:

```text
settle_liquidation_intent(
  intent,
  quote,
  loan,
  collateral_lot,
  borrower_usdc_account,
  pool_usdc_account,
  insurance_usdc_account,
  liquidator_usdc_account,
  liquidator_collateral_account,
  collateral_vault
)
```

Required checks:

- Loan is active or liquidating.
- Intent references the loan and collateral lot.
- Quote references the intent.
- Quote signer is allowed.
- Quote is not expired.
- Repayment amount covers minimum repayment.
- Liquidator USDC transfer succeeds.
- Pool receives principal plus interest owed, up to debt amount.
- Insurance receives configured protocol fee.
- Borrower receives remaining surplus.
- Collateral amount released cannot exceed locked collateral.
- Loan cannot settle twice.

MVP compatibility path:

- Existing backend can continue queueing `liquidation_events`.
- Existing escrow authority may execute release/seize operations only after service-side settlement checks pass.
- The production goal remains a single enforced settlement path where collateral release cannot happen unless USDC repayment and accounting happen in the same transaction or verifiable transaction bundle.

## Edge Cases

### No liquidator responds

Policy:

- Use CUSP backstop for MVP.
- Keep borrow caps small.
- Use conservative LTVs.
- Increase liquidation incentive within a configured cap.
- Add Dutch-auction style quote improvement only after the backstop path works.

### Liquidators lowball

Policy:

- Enforce `minimum_repayment_usdc`.
- Return all surplus to borrower after debt, interest, and protocol fee.
- Require multiple valid quotes for larger lots.
- Include CUSP backstop quote as price discipline.

### Borrower gets over-penalized

Policy:

- Partial liquidation is preferred when it can restore health.
- Full-lot RFQ must return surplus.
- Max borrower haircut is capped by risk tier and market configuration.
- Never transfer all collateral for only the debt amount unless collateral value has actually collapsed and no higher valid quote exists.

### Oracle or orderbook manipulation

Policy:

- Do not use last traded price as sole liquidation input.
- Prefer executable bid depth for the relevant side.
- Record price source, fill ratio, and timestamp in intent metadata.
- Pause liquidation creation if market data is stale, contradictory, or unavailable, except for expiry and explicit risk-off paths.

### Quote expires before settlement

Policy:

- Quotes must include expiry and nonce.
- Settlement must check current time against quote expiry and intent deadline.
- Expired winning quote falls back to next valid quote.

### Winning liquidator does not pay

Policy:

- Collateral never moves before USDC arrives.
- Mark quote `failed_to_settle`.
- Increment liquidator failed settlement count.
- Retry next valid quote or backstop.
- Add liquidator bonds before larger lots are allowed.

### Toxic collateral

Policy:

Markets should be disabled or heavily capped when they have:

- Low liquidity.
- Unclear resolution.
- Short expiry.
- High event volatility.
- Regulatory or eligibility uncertainty.
- Bad or missing exit path.
- Thin or unreliable orderbook.

## Implementation Phases

### Phase 0: Documentation and alignment

- Add this README.
- Mark old opposite-token liquidation as superseded for liquidation policy.
- Keep code unchanged.

Exit criteria:

- Team agrees RFQ liquidation is the primary target design.

### Phase 1: Backstop RFQ MVP

- Add RFQ tables.
- Add shared types.
- Add liquidator registry with CUSP backstop wallet.
- Convert queued `liquidation_events` into `liquidation_intents`.
- Add manual dashboard/API for viewing intents and submitting backstop quotes.
- Record settlement accounting in `liquidation_settlements`.

Exit criteria:

- One unhealthy loan can be turned into an intent, quoted by backstop, settled, and fully accounted.

### Phase 2: Trusted liquidators

- Add verified liquidator onboarding.
- Add signed quote validation.
- Add quote ranking and selection.
- Add fallback to next quote.
- Add operator review for larger lots.

Exit criteria:

- 1-3 trusted liquidators can compete on the same intent without operator-side manual transfers.

### Phase 3: Contract-enforced settlement

- Add explicit on-chain liquidation settlement instruction/accounts.
- Enforce USDC in before collateral out.
- Enforce debt, fee, surplus, and collateral release accounting.
- Add integration and invariant tests.

Exit criteria:

- Backend cannot release collateral unless settlement rules are satisfied.

### Phase 4: Scaled solver network

- Add liquidator bonds.
- Add websocket or polling feed.
- Add public liquidation dashboard.
- Add Dutch-auction fallback.
- Add insurance reserve reporting.

Exit criteria:

- Permissioned solver network can handle liquidations without relying on CUSP backstop as the normal path.

## Test Requirements

Backend tests:

- Health breach creates exactly one active intent per loan.
- Re-running the keeper reuses the active intent.
- Quote below minimum repayment is rejected.
- Expired quote is rejected.
- Duplicate nonce is rejected.
- Unverified liquidator quote is rejected.
- Best valid quote wins.
- Failed winning settlement falls back to next quote.
- No-quote intent falls back to backstop policy.

Accounting tests:

- Pool receives principal and interest before collateral release.
- Insurance receives protocol fee.
- Borrower receives surplus.
- Shortfall is recorded when repayment is insufficient after all valid recovery paths.
- Loan and collateral lot cannot finalize twice.

Program tests:

- Invalid intent/loan/collateral references fail.
- Expired quote fails.
- Unauthorized liquidator fails.
- Under-minimum repayment fails.
- Collateral release amount cannot exceed locked collateral.
- Settlement is one-shot.

Operational tests:

- Stale market data prevents LTV-breach intent creation.
- Expiry can still queue liquidation even if live orderbook is unavailable.
- Market halt queues `market_halt` intent with conservative minimum repayment.
- Backstop settlement path is auditable through DB records and transaction signatures.

## Product Language

Use this framing in product and investor materials:

```text
CUSP is building intent-based liquidation and RFQ settlement for prediction-market collateral.
```

User-facing explanation:

```text
If your loan becomes unsafe, CUSP asks verified liquidators to bid for your collateral. The pool is repaid first, the protocol fee goes to insurance, and any surplus is returned to you.
```

Do not describe the system as a generic liquidation bot. The differentiated product is the RFQ settlement layer for outcome-token risk.
