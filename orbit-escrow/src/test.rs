//! Local sandbox tests (Soroban test host; no network, no keys).
//! Rows required by the build brief: release, refund, fee cap,
//! double release, unauthorized — plus the state-machine guards.
use super::*;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{token, vec, Address, Env};

const XLM: i128 = 10_000_000;

struct Fixture {
    env: Env,
    client: Address,
    freelancer: Address,
    fee_recipient: Address,
    token: Address,
    contract: Address,
}

fn setup(fee_bps: u32) -> Fixture {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(admin);
    let token = sac.address();
    let client = Address::generate(&env);
    let freelancer = Address::generate(&env);
    let fee_recipient = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token).mint(&client, &(1_000 * XLM));
    let contract = env.register(OrbitEscrow, ());
    let c = OrbitEscrowClient::new(&env, &contract);
    c.initialize(
        &client,
        &freelancer,
        &token,
        &fee_recipient,
        &fee_bps,
        &vec![&env, 50 * XLM, 120 * XLM, 80 * XLM],
        &vec![&env, 1_000u32, 2_000, 3_000],
    );
    Fixture {
        env,
        client,
        freelancer,
        fee_recipient,
        token,
        contract,
    }
}

fn balance(f: &Fixture, who: &Address) -> i128 {
    token::Client::new(&f.env, &f.token).balance(who)
}

#[test]
fn release_pays_freelancer_minus_fee() {
    let f = setup(100); // 1%
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    assert_eq!(c.fund(&f.client), 250 * XLM);
    c.submit(&f.freelancer, &0);
    let (payout, fee) = c.release(&f.client, &0);
    assert_eq!(payout, 50 * XLM - 50 * XLM / 100);
    assert_eq!(fee, 50 * XLM / 100);
    assert_eq!(balance(&f, &f.freelancer), payout);
    assert_eq!(balance(&f, &f.fee_recipient), fee);
    assert_eq!(c.locked(), 200 * XLM);
    assert_eq!(c.milestone(&0).state, STATE_RELEASED);
}

#[test]
fn refund_after_deadline_returns_full_amount() {
    let f = setup(100);
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    c.fund(&f.client);
    let before = balance(&f, &f.client);
    f.env.ledger().with_mut(|l| l.sequence_number = 3_001);
    assert_eq!(c.refund_expired(&2), 80 * XLM);
    assert_eq!(balance(&f, &f.client), before + 80 * XLM);
    assert_eq!(balance(&f, &f.fee_recipient), 0); // no fee on refunds
    assert_eq!(c.milestone(&2).state, STATE_REFUNDED);
}

#[test]
fn refund_before_deadline_rejected() {
    let f = setup(100);
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    c.fund(&f.client);
    assert_eq!(
        c.try_refund_expired(&0),
        Err(Ok(Error::DeadlineNotReached))
    );
}

#[test]
fn fee_above_cap_rejected_at_initialize() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();
    let contract = env.register(OrbitEscrow, ());
    let c = OrbitEscrowClient::new(&env, &contract);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    let fee = Address::generate(&env);
    assert_eq!(
        c.try_initialize(
            &a,
            &b,
            &token,
            &fee,
            &(MAX_FEE_BPS + 1),
            &vec![&env, 50 * XLM],
            &vec![&env, 1_000u32],
        ),
        Err(Ok(Error::FeeBpsAboveCap))
    );
}

#[test]
fn fee_at_cap_accepted_and_exact() {
    let f = setup(MAX_FEE_BPS); // 10%
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    c.fund(&f.client);
    c.submit(&f.freelancer, &1);
    let (payout, fee) = c.release(&f.client, &1);
    assert_eq!(fee, 12 * XLM);
    assert_eq!(payout, 108 * XLM);
}

#[test]
fn double_release_rejected() {
    let f = setup(100);
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    c.fund(&f.client);
    c.submit(&f.freelancer, &0);
    c.release(&f.client, &0);
    assert_eq!(
        c.try_release(&f.client, &0),
        Err(Ok(Error::MilestoneNotSubmitted))
    );
    // and a released milestone cannot be refunded either
    f.env.ledger().with_mut(|l| l.sequence_number = 1_001);
    assert_eq!(
        c.try_refund_expired(&0),
        Err(Ok(Error::MilestoneAlreadySettled))
    );
}

#[test]
fn unauthorized_actors_rejected() {
    let f = setup(100);
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    let stranger = Address::generate(&f.env);
    assert_eq!(c.try_fund(&stranger), Err(Ok(Error::OnlyClient)));
    assert_eq!(c.try_fund(&f.freelancer), Err(Ok(Error::OnlyClient)));
    c.fund(&f.client);
    assert_eq!(
        c.try_submit(&f.client, &0),
        Err(Ok(Error::OnlyFreelancer))
    );
    assert_eq!(
        c.try_submit(&stranger, &0),
        Err(Ok(Error::OnlyFreelancer))
    );
    c.submit(&f.freelancer, &0);
    assert_eq!(
        c.try_release(&f.freelancer, &0),
        Err(Ok(Error::OnlyClient))
    );
    assert_eq!(
        c.try_release(&stranger, &0),
        Err(Ok(Error::OnlyClient))
    );
}

#[test]
fn release_before_submit_rejected() {
    let f = setup(100);
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    c.fund(&f.client);
    assert_eq!(
        c.try_release(&f.client, &0),
        Err(Ok(Error::MilestoneNotSubmitted))
    );
}

#[test]
fn double_fund_rejected() {
    let f = setup(100);
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    c.fund(&f.client);
    assert_eq!(c.try_fund(&f.client), Err(Ok(Error::AlreadyFunded)));
}

#[test]
fn submit_before_fund_rejected() {
    let f = setup(100);
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    assert_eq!(c.try_submit(&f.freelancer, &0), Err(Ok(Error::NotFunded)));
}

#[test]
fn conservation_full_lifecycle() {
    let f = setup(250); // 2.5%
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    let start = balance(&f, &f.client);
    c.fund(&f.client);
    c.submit(&f.freelancer, &0);
    c.release(&f.client, &0);
    c.submit(&f.freelancer, &1);
    c.release(&f.client, &1);
    f.env.ledger().with_mut(|l| l.sequence_number = 3_001);
    c.refund_expired(&2);
    assert_eq!(c.locked(), 0);
    assert_eq!(balance(&f, &f.contract), 0);
    let paid = balance(&f, &f.freelancer);
    let fees = balance(&f, &f.fee_recipient);
    let refunded = balance(&f, &f.client) - (start - 250 * XLM);
    assert_eq!(paid + fees + refunded, 250 * XLM);
}

#[test]
fn initialize_guards() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    let fee = Address::generate(&env);
    let contract = env.register(OrbitEscrow, ());
    let c = OrbitEscrowClient::new(&env, &contract);
    // same party both sides
    assert_eq!(
        c.try_initialize(&a, &a, &token, &fee, &100, &vec![&env, 50 * XLM], &vec![&env, 1_000u32]),
        Err(Ok(Error::PartiesMustDiffer))
    );
    // below minimum
    assert_eq!(
        c.try_initialize(&a, &b, &token, &fee, &100, &vec![&env, 1i128], &vec![&env, 1_000u32]),
        Err(Ok(Error::MilestoneBelowMinimum))
    );
    // empty milestones
    assert_eq!(
        c.try_initialize(&a, &b, &token, &fee, &100, &vec![&env], &vec![&env]),
        Err(Ok(Error::MilestonesRequired))
    );
    // valid, then second initialize rejected
    c.initialize(&a, &b, &token, &fee, &100, &vec![&env, 50 * XLM], &vec![&env, 1_000u32]);
    assert_eq!(
        c.try_initialize(&a, &b, &token, &fee, &100, &vec![&env, 50 * XLM], &vec![&env, 1_000u32]),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn milestone_index_out_of_range() {
    let f = setup(100);
    let c = OrbitEscrowClient::new(&f.env, &f.contract);
    c.fund(&f.client);
    assert_eq!(
        c.try_submit(&f.freelancer, &99),
        Err(Ok(Error::MilestoneIndexOutOfRange))
    );
}

#[test]
fn initialize_shape_guards() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    let fee = Address::generate(&env);
    let contract = env.register(OrbitEscrow, ());
    let c = OrbitEscrowClient::new(&env, &contract);
    // amounts/deadlines length mismatch
    assert_eq!(
        c.try_initialize(&a, &b, &token, &fee, &100, &vec![&env, 50 * XLM, 60 * XLM], &vec![&env, 1_000u32]),
        Err(Ok(Error::LengthMismatch))
    );
    // zero deadline
    assert_eq!(
        c.try_initialize(&a, &b, &token, &fee, &100, &vec![&env, 50 * XLM], &vec![&env, 0u32]),
        Err(Ok(Error::DeadlineMustBePositive))
    );
    // more than MAX_MILESTONES
    let mut amounts = vec![&env];
    let mut deadlines = vec![&env];
    for i in 0..(MAX_MILESTONES + 1) {
        amounts.push_back(50 * XLM);
        deadlines.push_back(1_000u32 + i);
    }
    assert_eq!(
        c.try_initialize(&a, &b, &token, &fee, &100, &amounts, &deadlines),
        Err(Ok(Error::TooManyMilestones))
    );
}

#[test]
fn fee_truncates_toward_zero_never_rounds_up() {
    // Odd stroop amount: fee = floor(amount * bps / 10_000); payout keeps
    // the remainder, payout + fee == amount exactly (no stroop created).
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();
    let client = Address::generate(&env);
    let freelancer = Address::generate(&env);
    let fee_recipient = Address::generate(&env);
    let amount: i128 = 1_000_003; // stroops, not divisible by the fee ratio
    token::StellarAssetClient::new(&env, &token).mint(&client, &amount);
    let contract = env.register(OrbitEscrow, ());
    let c = OrbitEscrowClient::new(&env, &contract);
    c.initialize(&client, &freelancer, &token, &fee_recipient, &333, &vec![&env, amount], &vec![&env, 1_000u32]);
    c.fund(&client);
    c.submit(&freelancer, &0);
    let (payout, fee) = c.release(&client, &0);
    assert_eq!(fee, amount * 333 / 10_000);
    assert_eq!(payout + fee, amount);
    assert_eq!(token::Client::new(&env, &token).balance(&contract), 0);
}

#[test]
fn initialize_requires_client_auth() {
    // No mock_all_auths: the named client's authorization is withheld.
    let env = Env::default();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();
    let client = Address::generate(&env);
    let freelancer = Address::generate(&env);
    let fee = Address::generate(&env);
    let contract = env.register(OrbitEscrow, ());
    let c = OrbitEscrowClient::new(&env, &contract);
    assert!(c
        .try_initialize(
            &client,
            &freelancer,
            &token,
            &fee,
            &100,
            &vec![&env, 50 * XLM],
            &vec![&env, 1_000u32],
        )
        .is_err());
    // Refusal happened before any storage write: still uninitialized.
    assert_eq!(c.try_client(), Err(Ok(Error::NotInitialized)));
    assert_eq!(c.milestone_count(), 0);
    assert!(!c.is_funded());
    // With client authorization, the same initialize succeeds.
    env.mock_all_auths();
    c.initialize(
        &client,
        &freelancer,
        &token,
        &fee,
        &100,
        &vec![&env, 50 * XLM],
        &vec![&env, 1_000u32],
    );
    assert_eq!(c.client(), client);
    // And a second initialize still refuses.
    assert_eq!(
        c.try_initialize(
            &client,
            &freelancer,
            &token,
            &fee,
            &100,
            &vec![&env, 50 * XLM],
            &vec![&env, 1_000u32],
        ),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn deadline_must_be_strictly_future() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin).address();
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    let fee = Address::generate(&env);
    let contract = env.register(OrbitEscrow, ());
    let c = OrbitEscrowClient::new(&env, &contract);
    // Past deadline refuses coded.
    assert_eq!(
        c.try_initialize(&a, &b, &token, &fee, &100, &vec![&env, 50 * XLM], &vec![&env, 99u32]),
        Err(Ok(Error::DeadlineNotInFuture))
    );
    // Equal-to-current deadline refuses coded.
    assert_eq!(
        c.try_initialize(&a, &b, &token, &fee, &100, &vec![&env, 50 * XLM], &vec![&env, 100u32]),
        Err(Ok(Error::DeadlineNotInFuture))
    );
    // Zero deadline still refuses with its own code.
    assert_eq!(
        c.try_initialize(&a, &b, &token, &fee, &100, &vec![&env, 50 * XLM], &vec![&env, 0u32]),
        Err(Ok(Error::DeadlineMustBePositive))
    );
    // One bad milestone among good ones refuses the whole initialize.
    assert_eq!(
        c.try_initialize(
            &a,
            &b,
            &token,
            &fee,
            &100,
            &vec![&env, 50 * XLM, 60 * XLM],
            &vec![&env, 1_000u32, 100u32],
        ),
        Err(Ok(Error::DeadlineNotInFuture))
    );
    assert_eq!(c.try_client(), Err(Ok(Error::NotInitialized)));
    // Current + 1 passes.
    c.initialize(&a, &b, &token, &fee, &100, &vec![&env, 50 * XLM], &vec![&env, 101u32]);
    assert_eq!(c.milestone(&0).deadline_ledger, 101);
}

#[test]
fn fund_failed_transfer_rolls_back_and_retry_succeeds() {
    // Funded=true is written before the transfer; a failed transfer must
    // roll the whole invocation back, leaving the escrow unfunded so the
    // client can retry once able to pay the exact total.
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin.clone()).address();
    let client = Address::generate(&env);
    let freelancer = Address::generate(&env);
    let fee = Address::generate(&env);
    let contract = env.register(OrbitEscrow, ());
    let c = OrbitEscrowClient::new(&env, &contract);
    c.initialize(
        &client,
        &freelancer,
        &token,
        &fee,
        &100,
        &vec![&env, 50 * XLM],
        &vec![&env, 1_000u32],
    );
    // Client holds nothing: the transfer fails.
    assert!(c.try_fund(&client).is_err());
    assert!(!c.is_funded());
    assert_eq!(token::Client::new(&env, &token).balance(&contract), 0);
    // Mint the exact total and retry: succeeds, exact total moves.
    token::StellarAssetClient::new(&env, &token).mint(&client, &(50 * XLM));
    assert_eq!(c.fund(&client), 50 * XLM);
    assert!(c.is_funded());
    assert_eq!(token::Client::new(&env, &token).balance(&contract), 50 * XLM);
    assert_eq!(token::Client::new(&env, &token).balance(&client), 0);
    // Double-fund still refuses.
    assert_eq!(c.try_fund(&client), Err(Ok(Error::AlreadyFunded)));
}
