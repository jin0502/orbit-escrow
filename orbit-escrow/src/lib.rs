//! OrbitEscrow — milestone escrow for cross-border freelance work, on Stellar.
//!
//! One contract instance holds one escrow. The client funds the full total
//! up front in a Stellar asset (XLM SAC or a USDC SAC); each milestone then
//! either releases to the freelancer on client approval (minus a capped
//! platform fee) or refunds to the client in full once its deadline ledger
//! has passed. Deadlines are ledger sequences, never wall-clock time, so no
//! party has to trust a clock. There is no admin key: after `initialize`,
//! no function can redirect milestone funds to anyone but the freelancer
//! (release), the client (refund), or the fee recipient (capped fee).
//!
//! Amounts are integer stroops / smallest asset units. No floats anywhere.
#![no_std]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, token, Address, Env, Vec,
};

/// Hard cap on the platform fee: 1000 bps = 10%. Enforced at initialize;
/// a fee above the cap is rejected, never silently clamped.
pub const MAX_FEE_BPS: u32 = 1_000;
pub const MAX_MILESTONES: u32 = 12;
/// 0.001 XLM floor per milestone (in stroops / smallest units).
pub const MIN_MILESTONE_AMOUNT: i128 = 10_000;

pub const STATE_PENDING: u32 = 0;
pub const STATE_SUBMITTED: u32 = 1;
pub const STATE_RELEASED: u32 = 2;
pub const STATE_REFUNDED: u32 = 3;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    PartiesMustDiffer = 3,
    FeeBpsAboveCap = 4,
    MilestonesRequired = 5,
    TooManyMilestones = 6,
    MilestoneBelowMinimum = 7,
    DeadlineMustBePositive = 8,
    LengthMismatch = 9,
    AlreadyFunded = 10,
    NotFunded = 11,
    OnlyClient = 12,
    OnlyFreelancer = 13,
    MilestoneIndexOutOfRange = 14,
    MilestoneNotPending = 15,
    MilestoneNotSubmitted = 16,
    MilestoneAlreadySettled = 17,
    DeadlineNotReached = 18,
    DeadlineNotInFuture = 19,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Milestone {
    pub amount: i128,
    pub deadline_ledger: u32,
    pub state: u32,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Client,
    Freelancer,
    Token,
    FeeRecipient,
    FeeBps,
    Milestones,
    Funded,
}

#[contract]
pub struct OrbitEscrow;

#[contractimpl]
impl OrbitEscrow {
    /// Register the escrow. Callable once, client authorization required.
    /// `amounts` and `deadlines` are parallel vectors (amount in stroops,
    /// deadline as a ledger sequence strictly greater than the current
    /// ledger sequence).
    pub fn initialize(
        env: Env,
        client: Address,
        freelancer: Address,
        token: Address,
        fee_recipient: Address,
        fee_bps: u32,
        amounts: Vec<i128>,
        deadlines: Vec<u32>,
    ) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Client) {
            return Err(Error::AlreadyInitialized);
        }
        // The named client must authorize registration before any storage
        // write, so a third party cannot bind a client address to terms
        // (parties, token, fee, milestones) the client never approved.
        client.require_auth();
        if client == freelancer {
            return Err(Error::PartiesMustDiffer);
        }
        if fee_bps > MAX_FEE_BPS {
            return Err(Error::FeeBpsAboveCap);
        }
        if amounts.len() != deadlines.len() {
            return Err(Error::LengthMismatch);
        }
        if amounts.is_empty() {
            return Err(Error::MilestonesRequired);
        }
        if amounts.len() > MAX_MILESTONES {
            return Err(Error::TooManyMilestones);
        }
        let mut milestones = Vec::new(&env);
        for i in 0..amounts.len() {
            let amount = amounts.get(i).unwrap();
            let deadline = deadlines.get(i).unwrap();
            if amount < MIN_MILESTONE_AMOUNT {
                return Err(Error::MilestoneBelowMinimum);
            }
            if deadline == 0 {
                return Err(Error::DeadlineMustBePositive);
            }
            // A deadline at or before the current ledger is already
            // refundable the moment the escrow is funded; require every
            // milestone deadline to be strictly in the future.
            if deadline <= env.ledger().sequence() {
                return Err(Error::DeadlineNotInFuture);
            }
            milestones.push_back(Milestone {
                amount,
                deadline_ledger: deadline,
                state: STATE_PENDING,
            });
        }
        env.storage().instance().extend_ttl(50_000, 100_000);
        let s = env.storage().instance();
        s.set(&DataKey::Client, &client);
        s.set(&DataKey::Freelancer, &freelancer);
        s.set(&DataKey::Token, &token);
        s.set(&DataKey::FeeRecipient, &fee_recipient);
        s.set(&DataKey::FeeBps, &fee_bps);
        s.set(&DataKey::Milestones, &milestones);
        s.set(&DataKey::Funded, &false);
        env.events()
            .publish((symbol_short!("created"),), Self::total(env.clone()));
        Ok(())
    }

    /// Client funds the exact escrow total into the contract.
    pub fn fund(env: Env, actor: Address) -> Result<i128, Error> {
        env.storage().instance().extend_ttl(50_000, 100_000);
        let client = Self::client(env.clone())?;
        if actor != client {
            return Err(Error::OnlyClient);
        }
        actor.require_auth();
        if Self::is_funded(env.clone()) {
            return Err(Error::AlreadyFunded);
        }
        let total = Self::total(env.clone());
        // Settle state before the transfer, matching release/refund, so
        // no re-entrant or repeated path can fund twice. If the transfer
        // fails, the whole invocation rolls back atomically and this
        // write is not persisted, leaving the escrow unfunded for retry.
        env.storage().instance().set(&DataKey::Funded, &true);
        Self::token_client(&env).transfer(&actor, &env.current_contract_address(), &total);
        env.events().publish((symbol_short!("funded"),), total);
        Ok(total)
    }

    /// Freelancer marks a milestone delivered.
    pub fn submit(env: Env, actor: Address, idx: u32) -> Result<(), Error> {
        env.storage().instance().extend_ttl(50_000, 100_000);
        let freelancer = Self::freelancer(env.clone())?;
        if actor != freelancer {
            return Err(Error::OnlyFreelancer);
        }
        actor.require_auth();
        if !Self::is_funded(env.clone()) {
            return Err(Error::NotFunded);
        }
        let mut milestones = Self::milestones(env.clone());
        let mut m = Self::get_milestone(&milestones, idx)?;
        if m.state != STATE_PENDING {
            return Err(Error::MilestoneNotPending);
        }
        m.state = STATE_SUBMITTED;
        milestones.set(idx, m);
        env.storage()
            .instance()
            .set(&DataKey::Milestones, &milestones);
        env.events().publish((symbol_short!("submitted"),), idx);
        Ok(())
    }

    /// Client approves a submitted milestone: freelancer receives
    /// `amount - fee`, the fee recipient receives `fee`. Returns
    /// `(payout, fee)`. A second release is rejected by state.
    pub fn release(env: Env, actor: Address, idx: u32) -> Result<(i128, i128), Error> {
        env.storage().instance().extend_ttl(50_000, 100_000);
        let client = Self::client(env.clone())?;
        if actor != client {
            return Err(Error::OnlyClient);
        }
        actor.require_auth();
        if !Self::is_funded(env.clone()) {
            return Err(Error::NotFunded);
        }
        let mut milestones = Self::milestones(env.clone());
        let mut m = Self::get_milestone(&milestones, idx)?;
        if m.state != STATE_SUBMITTED {
            return Err(Error::MilestoneNotSubmitted);
        }
        let fee_bps: u32 = env
            .storage()
            .instance()
            .get(&DataKey::FeeBps)
            .unwrap_or(0);
        let fee = m.amount * fee_bps as i128 / 10_000;
        let payout = m.amount - fee;
        // Settle state before transfers so the milestone can never pay twice.
        m.state = STATE_RELEASED;
        milestones.set(idx, m);
        env.storage()
            .instance()
            .set(&DataKey::Milestones, &milestones);
        let token = Self::token_client(&env);
        let freelancer = Self::freelancer(env.clone())?;
        token.transfer(&env.current_contract_address(), &freelancer, &payout);
        if fee > 0 {
            let fee_recipient: Address = env
                .storage()
                .instance()
                .get(&DataKey::FeeRecipient)
                .ok_or(Error::NotInitialized)?;
            token.transfer(&env.current_contract_address(), &fee_recipient, &fee);
        }
        env.events()
            .publish((symbol_short!("released"),), (idx, payout, fee));
        Ok((payout, fee))
    }

    /// Permissionless: after the deadline ledger, an unreleased milestone
    /// refunds to the client in full (no fee on refunds).
    pub fn refund_expired(env: Env, idx: u32) -> Result<i128, Error> {
        env.storage().instance().extend_ttl(50_000, 100_000);
        if !Self::is_funded(env.clone()) {
            return Err(Error::NotFunded);
        }
        let mut milestones = Self::milestones(env.clone());
        let mut m = Self::get_milestone(&milestones, idx)?;
        if m.state == STATE_RELEASED || m.state == STATE_REFUNDED {
            return Err(Error::MilestoneAlreadySettled);
        }
        if env.ledger().sequence() <= m.deadline_ledger {
            return Err(Error::DeadlineNotReached);
        }
        let amount = m.amount;
        m.state = STATE_REFUNDED;
        milestones.set(idx, m);
        env.storage()
            .instance()
            .set(&DataKey::Milestones, &milestones);
        let client = Self::client(env.clone())?;
        Self::token_client(&env).transfer(&env.current_contract_address(), &client, &amount);
        env.events()
            .publish((symbol_short!("refunded"),), (idx, amount));
        Ok(amount)
    }

    // ---- views ----

    pub fn client(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Client)
            .ok_or(Error::NotInitialized)
    }

    pub fn freelancer(env: Env) -> Result<Address, Error> {
        env.storage()
            .instance()
            .get(&DataKey::Freelancer)
            .ok_or(Error::NotInitialized)
    }

    pub fn is_funded(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::Funded)
            .unwrap_or(false)
    }

    pub fn total(env: Env) -> i128 {
        Self::milestones(env).iter().map(|m| m.amount).sum()
    }

    /// Stroops still locked in the contract for unsettled milestones.
    pub fn locked(env: Env) -> i128 {
        if !Self::is_funded(env.clone()) {
            return 0;
        }
        Self::milestones(env)
            .iter()
            .filter(|m| m.state == STATE_PENDING || m.state == STATE_SUBMITTED)
            .map(|m| m.amount)
            .sum()
    }

    pub fn milestone(env: Env, idx: u32) -> Result<Milestone, Error> {
        Self::get_milestone(&Self::milestones(env), idx)
    }

    pub fn milestone_count(env: Env) -> u32 {
        Self::milestones(env).len()
    }

    // ---- internals ----

    fn milestones(env: Env) -> Vec<Milestone> {
        env.storage()
            .instance()
            .get(&DataKey::Milestones)
            .unwrap_or_else(|| Vec::new(&env))
    }

    fn get_milestone(milestones: &Vec<Milestone>, idx: u32) -> Result<Milestone, Error> {
        milestones
            .get(idx)
            .ok_or(Error::MilestoneIndexOutOfRange)
    }

    fn token_client(env: &Env) -> token::Client<'_> {
        let token: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .expect("not initialized");
        token::Client::new(env, &token)
    }
}

#[cfg(test)]
mod test;
