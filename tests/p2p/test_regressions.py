"""Correctness invariants violated by pinned Java; never skip or xfail."""

def test_zero_per_user_cap_admits_nobody(accounts, connect):
    connect(accounts.create().client).closed(1008)
