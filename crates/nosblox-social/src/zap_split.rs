//! The split of one total over a package's tip recipients
//! (docs/design/verification-and-tips.md 3.12, row ZT11).
//!
//! The backend computes every share; the window never sends one. No
//! recipient is dropped, no weight is rescaled and no share is moved to
//! another recipient: a split that does not fit is refused as a whole.

use crate::{ErrorCode, Result, SocialError};

/// A tip-side rule: one provider request per recipient.
pub const MAX_TIP_RECIPIENTS: usize = 8;
pub const MIN_TOTAL_SAT: u64 = 1;
pub const MAX_TOTAL_SAT: u64 = 1_000_000;
pub const MIN_WEIGHT: u64 = 1;
pub const MAX_WEIGHT: u64 = 10_000;

fn amount_range() -> SocialError {
    SocialError::new(
        ErrorCode::ZapAmountRange,
        "Enter a whole amount from 1 to 1,000,000 sats.",
    )
}

/// `ZAP_AMOUNT_RANGE` unless `total_sat` is 1 to 1,000,000.
pub fn check_total(total_sat: u64) -> Result<()> {
    if (MIN_TOTAL_SAT..=MAX_TOTAL_SAT).contains(&total_sat) {
        Ok(())
    } else {
        Err(amount_range())
    }
}

/// Shares of `total_sat` by weight, in recipient order.
///
/// Share = floor(total * weight / sum(weights)); the leftover sats go one
/// each to the largest remainders, ties in recipient (manifest) order. The
/// shares always add up to the total. A contact tip is the one-recipient
/// case. A share may be 0 here; `check_shares` refuses that.
///
/// `ZAP_AMOUNT_RANGE`: total outside 1 to 1,000,000. `ZAP_NO_RECIPIENTS`: no
/// weight. `ZAP_RECIPIENTS_INVALID`: more than 8, or a weight outside 1 to
/// 10,000.
pub fn split_total(total_sat: u64, weights: &[u64]) -> Result<Vec<u64>> {
    check_total(total_sat)?;
    if weights.is_empty() {
        return Err(SocialError::new(
            ErrorCode::ZapNoRecipients,
            "This package lists no one to tip.",
        ));
    }
    if weights.len() > MAX_TIP_RECIPIENTS
        || weights
            .iter()
            .any(|weight| !(MIN_WEIGHT..=MAX_WEIGHT).contains(weight))
    {
        return Err(SocialError::new(
            ErrorCode::ZapRecipientsInvalid,
            "This package's tip recipients are not valid, so it cannot be tipped.",
        ));
    }
    // At most 8 * 10,000 and 1,000,000 * 10,000: no overflow in u64.
    let sum: u64 = weights.iter().sum();
    let mut shares: Vec<u64> = weights
        .iter()
        .map(|weight| total_sat * weight / sum)
        .collect();
    let assigned: u64 = shares.iter().sum();
    let mut order: Vec<usize> = (0..weights.len()).collect();
    // Stable: equal remainders stay in recipient order.
    order.sort_by_key(|index| std::cmp::Reverse(total_sat * weights[*index] % sum));
    let leftover = usize::try_from(total_sat - assigned).unwrap_or(usize::MAX);
    for index in order.into_iter().take(leftover) {
        shares[index] += 1;
    }
    Ok(shares)
}

/// Refuses the whole tip when any share is below 1 sat or outside that
/// recipient's `min_sat..=max_sat`: `ZAP_AMOUNT_RANGE` for one recipient,
/// `ZAP_SPLIT_INVALID` for a split.
pub fn check_shares(shares: &[u64], ranges: &[(u64, u64)]) -> Result<()> {
    if shares.is_empty() || shares.len() != ranges.len() {
        return Err(SocialError::new(
            ErrorCode::Internal,
            "The tip split could not be checked.",
        ));
    }
    let fits = shares
        .iter()
        .zip(ranges)
        .all(|(share, (min_sat, max_sat))| *share >= 1 && share >= min_sat && share <= max_sat);
    if fits {
        Ok(())
    } else if shares.len() == 1 {
        Err(SocialError::new(
            ErrorCode::ZapAmountRange,
            "That amount is outside what this recipient's Lightning provider accepts.",
        ))
    } else {
        Err(SocialError::new(
            ErrorCode::ZapSplitInvalid,
            "That total cannot be split between these recipients. Nothing was requested.",
        ))
    }
}

/// `split_total` then `check_shares`: the shares, or the refusal of the
/// whole tip, before any invoice is fetched.
pub fn review_split(total_sat: u64, recipients: &[(u64, (u64, u64))]) -> Result<Vec<u64>> {
    let weights: Vec<u64> = recipients.iter().map(|(weight, _)| *weight).collect();
    let ranges: Vec<(u64, u64)> = recipients.iter().map(|(_, range)| *range).collect();
    let shares = split_total(total_sat, &weights)?;
    check_shares(&shares, &ranges)?;
    Ok(shares)
}
