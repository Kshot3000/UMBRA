- `spend.bzkir`: Midnight's circuit for spending a private coin, unchanged from
  the crate `midnight-zswap` 9.0.1 (`static/spend.bzkir`, Apache-2.0, Copyright
  Midnight Foundation). Its SHA-256 is
  `7cb5bbcf67cb212a3336fb439a77e8f32f0aa8a56185c8e1247d6cbfc7300205`, as that
  crate lists it.
- `spend.bin`: a made-up coin and key that satisfy it. Nothing in it was ever
  on a network. `spend-sample.bin` is another one, for the plan.

The two witnesses come from `midnight-zswap`'s wallet code (`State::spend`, with
fixed seeds) and the witness step of `midnight-zkir` 2.2.0, which had to be made
public for that. Each is two lists of field elements, the circuit's memory and
its public inputs, with their lengths in front, and then the binding input.
