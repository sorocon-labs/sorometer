#![no_std]
//! Cross-contract token vault: deposits and withdraws a Stellar Asset Contract
//! token, exercising cross-contract invocation costs in Soroban.

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, token, Address, Env};

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Token,
    Balance(Address),
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum VaultError {
    InvalidAmount = 1,
    InsufficientBalance = 2,
}

#[contract]
pub struct Vault;

#[contractimpl]
impl Vault {
    pub fn __constructor(env: Env, token: Address) {
        env.storage().instance().set(&DataKey::Token, &token);
    }

    /// Transfers `amount` of the configured token from `from` into the vault
    /// and returns `from`'s updated vault balance.
    pub fn deposit(env: Env, from: Address, amount: i128) -> Result<i128, VaultError> {
        if amount <= 0 {
            return Err(VaultError::InvalidAmount);
        }
        from.require_auth();

        let token_addr: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .expect("vault token not initialized");
        let token_client = token::Client::new(&env, &token_addr);
        token_client.transfer(&from, &env.current_contract_address(), &amount);

        let key = DataKey::Balance(from);
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        let updated = current
            .checked_add(amount)
            .ok_or(VaultError::InvalidAmount)?;
        env.storage().persistent().set(&key, &updated);
        Ok(updated)
    }

    /// Transfers `amount` of the configured token from the vault back to `to`
    /// and returns `to`'s remaining vault balance.
    pub fn withdraw(env: Env, to: Address, amount: i128) -> Result<i128, VaultError> {
        if amount <= 0 {
            return Err(VaultError::InvalidAmount);
        }
        to.require_auth();

        let key = DataKey::Balance(to.clone());
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        if current < amount {
            return Err(VaultError::InsufficientBalance);
        }

        let token_addr: Address = env
            .storage()
            .instance()
            .get(&DataKey::Token)
            .expect("vault token not initialized");
        let token_client = token::Client::new(&env, &token_addr);
        token_client.transfer(&env.current_contract_address(), &to, &amount);

        let updated = current - amount;
        env.storage().persistent().set(&key, &updated);
        Ok(updated)
    }

    /// Returns the vault balance recorded for `user`.
    pub fn balance(env: Env, user: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::Balance(user))
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{testutils::Address as _, token::StellarAssetClient};

    #[test]
    fn deposit_and_withdraw_round_trip() {
        let env = Env::default();
        env.mock_all_auths();

        let admin = Address::generate(&env);
        let alice = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(admin);
        let token_addr = sac.address();
        let sac_admin = StellarAssetClient::new(&env, &token_addr);
        let token_client = token::Client::new(&env, &token_addr);
        sac_admin.mint(&alice, &1_000);

        let vault_id = env.register(Vault, (&token_addr,));
        let vault = VaultClient::new(&env, &vault_id);

        assert_eq!(vault.balance(&alice), 0);
        assert_eq!(vault.deposit(&alice, &400), 400);
        assert_eq!(vault.balance(&alice), 400);
        assert_eq!(token_client.balance(&alice), 600);
        assert_eq!(token_client.balance(&vault_id), 400);

        assert_eq!(vault.withdraw(&alice, &150), 250);
        assert_eq!(vault.balance(&alice), 250);
        assert_eq!(token_client.balance(&alice), 750);
        assert_eq!(token_client.balance(&vault_id), 250);
    }

    #[test]
    fn rejects_zero_or_overdraw() {
        let env = Env::default();
        env.mock_all_auths();

        let admin = Address::generate(&env);
        let alice = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(admin);
        let token_addr = sac.address();
        StellarAssetClient::new(&env, &token_addr).mint(&alice, &500);

        let vault_id = env.register(Vault, (&token_addr,));
        let vault = VaultClient::new(&env, &vault_id);

        assert_eq!(
            vault.try_deposit(&alice, &0),
            Err(Ok(VaultError::InvalidAmount))
        );
        assert_eq!(
            vault.try_withdraw(&alice, &10),
            Err(Ok(VaultError::InsufficientBalance))
        );
    }
}
