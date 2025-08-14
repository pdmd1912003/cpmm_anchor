use anchor_lang::prelude::*;
use anchor_spl::associated_token::AssociatedToken;
use anchor_spl::token::{self, Mint, MintTo, Token, TokenAccount, Transfer};

declare_id!("EfQgQrUsRwk4oVgvEoRKBnTXLU8HQVncwbg87WqdQLY");

#[program]
pub mod cpmm_anchor {

    use super::*;

    pub fn create_pool(
        ctx: Context<CreatePool>,
        mint_a_amount: u64,
        mint_b_amount: u64,
        trade_fee_rate: u32,
        protocol_fee_rate: u32,
    ) -> Result<()> {
        // Store all account info we need upfront
        let mint_a_key = ctx.accounts.mint_a.key();
        let mint_b_key = ctx.accounts.mint_b.key();
        let lp_mint_key = ctx.accounts.lp_mint.key();
        let bump = ctx.bumps.pool;
        let pool_info = ctx.accounts.pool.to_account_info();
        
        // Store seeds for later use
        let pool_seeds = &[
            b"pool",
            mint_a_key.as_ref(),
            mint_b_key.as_ref(),
            &[bump],
        ];
        
        // Initialize pool state
        {
            let pool = &mut ctx.accounts.pool;
            pool.mint_a = mint_a_key;
            pool.mint_b = mint_b_key;
            pool.lp_mint = lp_mint_key;
            pool.reserve_a = mint_a_amount;
            pool.reserve_b = mint_b_amount;
            pool.trade_fee_rate = trade_fee_rate; // e.g., 2500 for 0.25%
            pool.protocol_fee_rate = protocol_fee_rate; // e.g., 120000 for 1.2%
            pool.bump = bump;
        }

        // Transfer token A from user to vault
        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.user_token_a.to_account_info(),
                    to: ctx.accounts.vault_a.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            mint_a_amount,
        )?;

        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.user_token_b.to_account_info(),
                    to: ctx.accounts.vault_b.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            mint_b_amount,
        )?;

        let product = (mint_a_amount as u128) * (mint_b_amount as u128);
        let mut x = product;
        let mut y = (x + 1) >> 1;
        while y < x {
            x = y;
            y = (x + product / x) >> 1;
        }
        let lp_amount = x.try_into().unwrap();

        // Mint LP tokens to user
        token::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                MintTo {
                    mint: ctx.accounts.lp_mint.to_account_info(),
                    to: ctx.accounts.user_lp_token.to_account_info(),
                    authority: pool_info,
                },
                &[pool_seeds],
            ),
            lp_amount,
        )?;
        Ok(())
    }

    pub fn add_liquidity(ctx: Context<AddLiquidity>, amount_a: u64, amount_b: u64) -> Result<()> {
        // Store all pool data we need upfront
        let reserve_a = ctx.accounts.pool.reserve_a;
        let reserve_b = ctx.accounts.pool.reserve_b;
        let mint_a = ctx.accounts.pool.mint_a;
        let mint_b = ctx.accounts.pool.mint_b;
        let bump = ctx.accounts.pool.bump;
        let pool_info = ctx.accounts.pool.to_account_info();

        // Check ratio matches current reserves
        if amount_a as u128 * reserve_b as u128 != amount_b as u128 * reserve_a as u128 {
            return err!(ErrorCode::InvalidLiquidityRatio);
        }

        // Transfer to vaults
        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.user_token_a.to_account_info(),
                    to: ctx.accounts.vault_a.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            amount_a,
        )?;

        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.user_token_b.to_account_info(),
                    to: ctx.accounts.vault_b.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            amount_b,
        )?;

        // Mint LP tokens based on share
        let lp_supply = ctx.accounts.lp_mint.supply;
        let lp_amount = if lp_supply == 0 {
            // Calculate square root for initial liquidity
            let product = (amount_a as u128) * (amount_b as u128);
            let mut x = product;
            let mut y = (x + 1) >> 1;
            while y < x {
                x = y;
                y = (x + product / x) >> 1;
            }
            x.try_into().unwrap()
        } else {
            amount_a * lp_supply / reserve_a
        };

        let seeds = &[
            b"pool",
            mint_a.as_ref(),
            mint_b.as_ref(),
            &[bump],
        ];

        token::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                MintTo {
                    mint: ctx.accounts.lp_mint.to_account_info(),
                    to: ctx.accounts.user_lp_token.to_account_info(),
                    authority: pool_info,
                },
                &[seeds],
            ),
            lp_amount,
        )?;

        // Update pool reserves at the end
        let pool = &mut ctx.accounts.pool;
        pool.reserve_a += amount_a;
        pool.reserve_b += amount_b;

        Ok(())
    }

    pub fn swap(ctx: Context<Swap>, amount_in: u64, min_amount_out: u64, is_a_to_b: bool) -> Result<()> {
        // Store pool data we need
        let trade_fee_rate = ctx.accounts.pool.trade_fee_rate;
        let bump = ctx.accounts.pool.bump;
        let mint_a = ctx.accounts.pool.mint_a;
        let mint_b = ctx.accounts.pool.mint_b;
        let reserve_a = ctx.accounts.pool.reserve_a;
        let reserve_b = ctx.accounts.pool.reserve_b;
        let pool_info = ctx.accounts.pool.to_account_info();

        // Calculate amount out with fee
        let fee = amount_in * trade_fee_rate as u64 / 100_0000;
        let amount_in_after_fee = amount_in - fee;
        let (reserve_in, reserve_out) = if is_a_to_b {
            (reserve_a, reserve_b)
        } else {
            (reserve_b, reserve_a)
        };
        let amount_out = amount_in_after_fee * reserve_out / (reserve_in + amount_in_after_fee);

        if amount_out < min_amount_out {
            return err!(ErrorCode::SlippageExceeded);
        }

        // Transfer input to vault
        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.user_token_in.to_account_info(),
                    to: ctx.accounts.vault_in.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            amount_in,
        )?;

        let seeds = &[
            b"pool",
            mint_a.as_ref(),
            mint_b.as_ref(),
            &[bump],
        ];

        // Transfer output from vault
        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.vault_out.to_account_info(),
                    to: ctx.accounts.user_token_out.to_account_info(),
                    authority: pool_info,
                },
                &[seeds],
            ),
            amount_out,
        )?;

        // Update reserves at the end
        let pool = &mut ctx.accounts.pool;
        if is_a_to_b {
            pool.reserve_a += amount_in_after_fee;
            pool.reserve_b -= amount_out;
        } else {
            pool.reserve_b += amount_in_after_fee;
            pool.reserve_a -= amount_out;
        };

        Ok(())
    }
}

#[derive(Accounts)]
#[instruction(mint_a_amount: u64, mint_b_amount: u64, trade_fee_rate: u32, protocol_fee_rate: u32)]
pub struct CreatePool<'info> {
    #[account(init, payer = user, space = Pool::LEN, seeds = [b"pool", mint_a.key().as_ref(), mint_b.key().as_ref()], bump)]
    pub pool: Account<'info, Pool>,
    pub mint_a: Account<'info, Mint>,
    pub mint_b: Account<'info, Mint>,
    #[account(init, payer = user, mint::decimals = 9, mint::authority = pool)]
    pub lp_mint: Account<'info, Mint>,
    #[account(init, payer = user, token::mint = mint_a, token::authority = pool)]
    pub vault_a: Account<'info, TokenAccount>,
    #[account(init, payer = user, token::mint = mint_b, token::authority = pool)]
    pub vault_b: Account<'info, TokenAccount>,
    #[account(mut, token::mint = mint_a, token::authority = user)]
    pub user_token_a: Account<'info, TokenAccount>,
    #[account(mut, token::mint = mint_b, token::authority = user)]
    pub user_token_b: Account<'info, TokenAccount>,
    #[account(init_if_needed, payer = user, associated_token::mint = lp_mint, associated_token::authority = user)]
    pub user_lp_token: Account<'info, TokenAccount>,
    #[account(mut)]
    pub user: Signer<'info>,
    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct AddLiquidity<'info> {
    #[account(mut)]
    pub pool: Account<'info, Pool>,
    #[account(mut)]
    pub vault_a: Account<'info, TokenAccount>,
    #[account(mut)]
    pub vault_b: Account<'info, TokenAccount>,
    #[account(mut)]
    pub user_token_a: Account<'info, TokenAccount>,
    #[account(mut)]
    pub user_token_b: Account<'info, TokenAccount>,
    #[account(mut)]
    pub user_lp_token: Account<'info, TokenAccount>,
    #[account(mut)]
    pub lp_mint: Account<'info, Mint>,
    #[account(mut)]
    pub user: Signer<'info>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct Swap<'info> {
    #[account(mut)]
    pub pool: Account<'info, Pool>,
    #[account(mut)]
    pub vault_in: Account<'info, TokenAccount>,
    #[account(mut)]
    pub vault_out: Account<'info, TokenAccount>,
    #[account(mut)]
    pub user_token_in: Account<'info, TokenAccount>,
    #[account(mut)]
    pub user_token_out: Account<'info, TokenAccount>,
    #[account(mut)]
    pub user: Signer<'info>,
    pub token_program: Program<'info, Token>,
}
#[account]
pub struct Pool {
    pub mint_a: Pubkey,
    pub mint_b: Pubkey,
    pub lp_mint: Pubkey,
    pub reserve_a: u64,
    pub reserve_b: u64,
    pub trade_fee_rate: u32,
    pub protocol_fee_rate: u32,
    pub bump: u8,
}

impl Pool {
    pub const LEN: usize = 8 + 32 * 3 + 8 * 2 + 4 * 2 + 1;
}

#[error_code]
pub enum ErrorCode {
    #[msg("Invalid liquidity ratio")]
    InvalidLiquidityRatio,
    #[msg("Slippage exceeded")]
    SlippageExceeded,
}
