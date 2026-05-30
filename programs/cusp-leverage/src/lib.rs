use anchor_lang::prelude::*;
use anchor_lang::solana_program::program_error::ProgramError;
use anchor_spl::token::{self, Mint, Token, TokenAccount, Transfer};

declare_id!("HTPcC7PNEGG3w6Tj5VSR9HQTQhELqqQRxKTiWkDUm6uF");

const PROTOCOL_SEED: &[u8] = b"protocol";
const POSITION_SEED: &[u8] = b"position";
const ESCROW_SEED: &[u8] = b"escrow";
const DISC_LEN: usize = 8;
const PROTOCOL_STATE_SPACE: usize = DISC_LEN + 32 + 32 + 2 + 1 + 8 + 8 + 8 + 1 + 1;
const POSITION_SPACE: usize = DISC_LEN + 32 + 32 + 1 + 8 + 8 + 8 + 2 + 8 + 2 + 1 + 8 + 8 + 1 + 1 + 8;
const MAX_BPS: u16 = 10_000;

#[program]
pub mod cusp_leverage {
    use super::*;

    pub fn initialize(ctx: Context<Initialize>, max_leverage: u16) -> Result<()> {
        if max_leverage < 100 {
            return Err(LeverageError::InvalidLeverage.into());
        }
        let protocol_state = &mut ctx.accounts.protocol_state;
        protocol_state.admin = ctx.accounts.admin.key();
        protocol_state.usdc_mint = ctx.accounts.usdc_mint.key();
        protocol_state.max_leverage = max_leverage;
        protocol_state.liquidation_threshold = 80;
        protocol_state.total_positions = 0;
        protocol_state.total_open_positions = 0;
        protocol_state.total_volume = 0;
        protocol_state.bump = ctx.bumps.protocol_state;
        protocol_state.is_paused = false;
        Ok(())
    }

    pub fn open_position(
        ctx: Context<OpenPosition>,
        margin_usdc: u64,
        leverage_bps: u16,
        market_ticker: [u8; 32],
        side: Side,
    ) -> Result<()> {
        let protocol_state = &mut ctx.accounts.protocol_state;
        if protocol_state.is_paused {
            return Err(LeverageError::ProtocolPaused.into());
        }
        if margin_usdc < 1_000_000 {
            return Err(LeverageError::MarginTooLow.into());
        }
        if leverage_bps < 100 || leverage_bps > protocol_state.max_leverage {
            return Err(LeverageError::InvalidLeverage.into());
        }
        if ctx.accounts.usdc_mint.key() != protocol_state.usdc_mint {
            return Err(LeverageError::InvalidAccount.into());
        }
        if ctx.accounts.usdc_mint.decimals != 6 {
            return Err(LeverageError::InvalidAccount.into());
        }
        if ctx.accounts.user_usdc_account.mint != protocol_state.usdc_mint
            || ctx.accounts.user_usdc_account.owner != ctx.accounts.user.key()
        {
            return Err(LeverageError::InvalidAccount.into());
        }

        let position_id = protocol_state.total_positions;
        let (expected_position, position_bump) =
            position_pda(&ctx.accounts.user.key(), position_id, ctx.program_id);
        let (expected_escrow, escrow_bump) =
            escrow_pda(&ctx.accounts.user.key(), position_id, ctx.program_id);
        if ctx.accounts.position.key() != expected_position
            || ctx.accounts.position_escrow.key() != expected_escrow
        {
            return Err(LeverageError::InvalidAccount.into());
        }

        let (total_usdc, borrowed_usdc) = compute_total_and_borrowed(margin_usdc, leverage_bps)?;
        token::transfer(CpiContext::new(
            ctx.accounts.token_program.to_account_info(),
            Transfer {
                from: ctx.accounts.user_usdc_account.to_account_info(),
                to: ctx.accounts.position_escrow.to_account_info(),
                authority: ctx.accounts.user.to_account_info(),
            },
        ), margin_usdc)?;

        let position = &mut ctx.accounts.position;
        position.owner = ctx.accounts.user.key();
        position.market_ticker = market_ticker;
        position.side = side;
        position.margin_usdc = margin_usdc;
        position.borrowed_usdc = borrowed_usdc;
        position.total_usdc = total_usdc;
        position.leverage_bps = leverage_bps;
        position.outcome_tokens = 0;
        position.entry_price_bps = 0;
        position.status = PositionStatus::Pending;
        position.opened_at = Clock::get()?.unix_timestamp;
        position.closed_at = 0;
        position.bump = position_bump;
        position.escrow_bump = escrow_bump;
        position.position_id = position_id;

        protocol_state.total_positions = protocol_state
            .total_positions
            .checked_add(1)
            .ok_or(LeverageError::Overflow)?;
        protocol_state.total_open_positions = protocol_state
            .total_open_positions
            .checked_add(1)
            .ok_or(LeverageError::Overflow)?;
        protocol_state.total_volume = protocol_state
            .total_volume
            .checked_add(total_usdc)
            .ok_or(LeverageError::Overflow)?;

        Ok(())
    }

    pub fn fill_position(
        ctx: Context<FillPosition>,
        outcome_tokens: u64,
        entry_price_bps: u16,
    ) -> Result<()> {
        authorize_admin(&ctx.accounts.protocol_state, &ctx.accounts.admin.key())?;
        validate_position_pda(&ctx.accounts.position, ctx.program_id)?;

        let position = &mut ctx.accounts.position;
        if position.status != PositionStatus::Pending {
            return Err(LeverageError::InvalidPositionStatus.into());
        }
        if entry_price_bps > MAX_BPS {
            return Err(LeverageError::InvalidInstruction.into());
        }

        position.outcome_tokens = outcome_tokens;
        position.entry_price_bps = entry_price_bps;
        position.status = PositionStatus::Open;
        Ok(())
    }

    pub fn close_position(ctx: Context<ClosePosition>, usdc_received: u64) -> Result<()> {
        authorize_admin(&ctx.accounts.protocol_state, &ctx.accounts.admin.key())?;
        validate_position_pda(&ctx.accounts.position, ctx.program_id)?;

        let protocol_state = &mut ctx.accounts.protocol_state;
        let position = &mut ctx.accounts.position;
        if position.status != PositionStatus::Open {
            return Err(LeverageError::InvalidPositionStatus.into());
        }
        if ctx.accounts.position_owner.key() != position.owner {
            return Err(LeverageError::InvalidAccount.into());
        }

        let expected_escrow = escrow_pda(&position.owner, position.position_id, ctx.program_id).0;
        if ctx.accounts.position_escrow.key() != expected_escrow {
            return Err(LeverageError::InvalidAccount.into());
        }
        if ctx.accounts.position_escrow.mint != protocol_state.usdc_mint
            || ctx.accounts.position_escrow.owner != ctx.accounts.position_escrow.key()
            || ctx.accounts.user_usdc_account.mint != protocol_state.usdc_mint
            || ctx.accounts.user_usdc_account.owner != position.owner
        {
            return Err(LeverageError::InvalidAccount.into());
        }

        let user_return =
            compute_user_return(position.borrowed_usdc, usdc_received, position.margin_usdc);
        if user_return > 0 {
            let seeds = &[
                ESCROW_SEED,
                position.owner.as_ref(),
                &position.position_id.to_le_bytes(),
                &[position.escrow_bump],
            ];
            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    Transfer {
                        from: ctx.accounts.position_escrow.to_account_info(),
                        to: ctx.accounts.user_usdc_account.to_account_info(),
                        authority: ctx.accounts.position_escrow.to_account_info(),
                    },
                    &[seeds],
                ),
                user_return,
            )?;
        }

        position.status = PositionStatus::Closed;
        position.closed_at = Clock::get()?.unix_timestamp;
        protocol_state.total_open_positions = protocol_state
            .total_open_positions
            .checked_sub(1)
            .ok_or(LeverageError::Overflow)?;
        Ok(())
    }

    pub fn liquidate(ctx: Context<Liquidate>, current_price_bps: u16) -> Result<()> {
        authorize_admin(&ctx.accounts.protocol_state, &ctx.accounts.liquidator.key())?;
        validate_position_pda(&ctx.accounts.position, ctx.program_id)?;
        if current_price_bps > MAX_BPS {
            return Err(LeverageError::InvalidInstruction.into());
        }

        let protocol_state = &mut ctx.accounts.protocol_state;
        let position = &mut ctx.accounts.position;
        if position.status != PositionStatus::Open {
            return Err(LeverageError::InvalidPositionStatus.into());
        }

        let (current_value, liquidation_value) = compute_liquidation_values(
            position.outcome_tokens,
            current_price_bps,
            position.borrowed_usdc,
            protocol_state.liquidation_threshold,
        )?;
        if current_value > liquidation_value {
            return Err(LeverageError::NotLiquidatable.into());
        }

        position.status = PositionStatus::Liquidated;
        position.closed_at = Clock::get()?.unix_timestamp;
        protocol_state.total_open_positions = protocol_state
            .total_open_positions
            .checked_sub(1)
            .ok_or(LeverageError::Overflow)?;
        Ok(())
    }

    pub fn set_paused(ctx: Context<SetPaused>, paused: bool) -> Result<()> {
        authorize_admin(&ctx.accounts.protocol_state, &ctx.accounts.admin.key())?;
        ctx.accounts.protocol_state.is_paused = paused;
        Ok(())
    }
}

#[derive(Accounts)]
pub struct Initialize<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(
        init,
        payer = admin,
        space = PROTOCOL_STATE_SPACE,
        seeds = [PROTOCOL_SEED],
        bump
    )]
    pub protocol_state: Account<'info, ProtocolState>,
    pub usdc_mint: Account<'info, Mint>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct OpenPosition<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    #[account(mut, seeds = [PROTOCOL_SEED], bump = protocol_state.bump)]
    pub protocol_state: Account<'info, ProtocolState>,
    #[account(
        init,
        payer = user,
        space = POSITION_SPACE,
        seeds = [POSITION_SEED, user.key().as_ref(), &protocol_state.total_positions.to_le_bytes()],
        bump
    )]
    pub position: Account<'info, Position>,
    #[account(
        init,
        payer = user,
        seeds = [ESCROW_SEED, user.key().as_ref(), &protocol_state.total_positions.to_le_bytes()],
        bump,
        token::mint = usdc_mint,
        token::authority = position_escrow
    )]
    pub position_escrow: Account<'info, TokenAccount>,
    pub usdc_mint: Account<'info, Mint>,
    #[account(mut)]
    pub user_usdc_account: Account<'info, TokenAccount>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct FillPosition<'info> {
    pub admin: Signer<'info>,
    #[account(seeds = [PROTOCOL_SEED], bump = protocol_state.bump)]
    pub protocol_state: Account<'info, ProtocolState>,
    #[account(mut)]
    pub position: Account<'info, Position>,
}

#[derive(Accounts)]
pub struct ClosePosition<'info> {
    pub admin: Signer<'info>,
    #[account(mut, seeds = [PROTOCOL_SEED], bump = protocol_state.bump)]
    pub protocol_state: Account<'info, ProtocolState>,
    #[account(mut)]
    pub position: Account<'info, Position>,
    /// CHECK: owner key is checked against position.owner.
    pub position_owner: UncheckedAccount<'info>,
    #[account(mut)]
    pub position_escrow: Account<'info, TokenAccount>,
    #[account(mut)]
    pub user_usdc_account: Account<'info, TokenAccount>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct Liquidate<'info> {
    pub liquidator: Signer<'info>,
    #[account(mut, seeds = [PROTOCOL_SEED], bump = protocol_state.bump)]
    pub protocol_state: Account<'info, ProtocolState>,
    #[account(mut)]
    pub position: Account<'info, Position>,
}

#[derive(Accounts)]
pub struct SetPaused<'info> {
    pub admin: Signer<'info>,
    #[account(mut, seeds = [PROTOCOL_SEED], bump = protocol_state.bump)]
    pub protocol_state: Account<'info, ProtocolState>,
}

#[derive(AnchorSerialize, AnchorDeserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Yes,
    No,
}

#[derive(AnchorSerialize, AnchorDeserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionStatus {
    Pending,
    Open,
    Closed,
    Liquidated,
}

#[account]
#[derive(Debug)]
pub struct ProtocolState {
    pub admin: Pubkey,
    pub usdc_mint: Pubkey,
    pub max_leverage: u16,
    pub liquidation_threshold: u8,
    pub total_positions: u64,
    pub total_open_positions: u64,
    pub total_volume: u64,
    pub bump: u8,
    pub is_paused: bool,
}

#[account]
#[derive(Debug)]
pub struct Position {
    pub owner: Pubkey,
    pub market_ticker: [u8; 32],
    pub side: Side,
    pub margin_usdc: u64,
    pub borrowed_usdc: u64,
    pub total_usdc: u64,
    pub leverage_bps: u16,
    pub outcome_tokens: u64,
    pub entry_price_bps: u16,
    pub status: PositionStatus,
    pub opened_at: i64,
    pub closed_at: i64,
    pub bump: u8,
    pub escrow_bump: u8,
    pub position_id: u64,
}

#[repr(u32)]
enum LeverageError {
    MarginTooLow = 1,
    InvalidLeverage = 2,
    InvalidPositionStatus = 3,
    NotLiquidatable = 4,
    ProtocolPaused = 5,
    Unauthorized = 6,
    InvalidInstruction = 7,
    InvalidAccount = 8,
    Overflow = 9,
}

impl From<LeverageError> for ProgramError {
    fn from(value: LeverageError) -> Self {
        ProgramError::Custom(value as u32)
    }
}

impl From<LeverageError> for anchor_lang::error::Error {
    fn from(value: LeverageError) -> Self {
        ProgramError::from(value).into()
    }
}

fn authorize_admin(protocol_state: &ProtocolState, signer: &Pubkey) -> Result<()> {
    if protocol_state.admin != *signer {
        return Err(LeverageError::Unauthorized.into());
    }
    Ok(())
}

fn validate_position_pda(position_account: &Account<Position>, program_id: &Pubkey) -> Result<()> {
    let position: &Position = position_account;
    let (expected_position, expected_bump) = position_pda(&position.owner, position.position_id, program_id);
    if position_account.key() != expected_position || position.bump != expected_bump {
        return Err(LeverageError::InvalidAccount.into());
    }
    Ok(())
}

fn position_pda(owner: &Pubkey, position_id: u64, program_id: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[POSITION_SEED, owner.as_ref(), &position_id.to_le_bytes()], program_id)
}

fn escrow_pda(owner: &Pubkey, position_id: u64, program_id: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[ESCROW_SEED, owner.as_ref(), &position_id.to_le_bytes()], program_id)
}

fn compute_total_and_borrowed(margin_usdc: u64, leverage_bps: u16) -> Result<(u64, u64)> {
    let total_usdc = ((margin_usdc as u128)
        .checked_mul(leverage_bps as u128)
        .ok_or(LeverageError::Overflow)?
        .checked_div(100)
        .ok_or(LeverageError::Overflow)?) as u64;
    let borrowed_usdc = total_usdc.saturating_sub(margin_usdc);
    Ok((total_usdc, borrowed_usdc))
}

fn compute_user_return(repay_amount: u64, usdc_received: u64, margin_usdc: u64) -> u64 {
    if usdc_received > repay_amount {
        usdc_received.saturating_sub(repay_amount)
    } else {
        let loss = repay_amount.saturating_sub(usdc_received);
        margin_usdc.saturating_sub(loss)
    }
}

fn compute_liquidation_values(
    outcome_tokens: u64,
    current_price_bps: u16,
    borrowed_usdc: u64,
    liquidation_threshold: u8,
) -> Result<(u64, u64)> {
    let current_value = ((outcome_tokens as u128)
        .checked_mul(current_price_bps as u128)
        .ok_or(LeverageError::Overflow)?
        .checked_div(10_000)
        .ok_or(LeverageError::Overflow)?) as u64;
    let liquidation_value = ((borrowed_usdc as u128)
        .checked_mul(liquidation_threshold as u128)
        .ok_or(LeverageError::Overflow)?
        .checked_div(100)
        .ok_or(LeverageError::Overflow)?) as u64;
    Ok((current_value, liquidation_value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_total_and_borrowed_amounts() {
        let (total, borrowed) = compute_total_and_borrowed(2_000_000, 300).unwrap();
        assert_eq!(total, 6_000_000);
        assert_eq!(borrowed, 4_000_000);
    }

    #[test]
    fn computes_profit_return() {
        let user_return = compute_user_return(4_000_000, 5_500_000, 2_000_000);
        assert_eq!(user_return, 1_500_000);
    }

    #[test]
    fn computes_loss_return_from_margin() {
        let user_return = compute_user_return(4_000_000, 3_000_000, 2_000_000);
        assert_eq!(user_return, 1_000_000);
    }

    #[test]
    fn liquidation_threshold_matches_expected_formula() {
        let (current_value, liquidation_value) =
            compute_liquidation_values(10_000_000, 3500, 4_000_000, 80).unwrap();
        assert_eq!(current_value, 3_500_000);
        assert_eq!(liquidation_value, 3_200_000);
    }
}
