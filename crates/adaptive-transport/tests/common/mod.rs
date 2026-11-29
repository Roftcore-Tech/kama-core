//! [ÖLÇÜM REJİMİ · S1a] Ölçüm düzeneklerinin ortak test modülü (yalnız test kodu): anahtarlı kayıp
//! ([`keyed`], tek kaynak), tohum anahtarları ([`tohum`]) ve ön-kayıtlı karar kuralları
//! ([`kural`]). `start_budget_sim`, `starved_line_sim` ve `ack_bitmap_return_loss` `mod common;`
//! ile, `kama-integration` `asym_product_outcome` yalnız [`keyed`]'i `#[path]` ile derler.

// Her test crate'i yardımcıların bir alt kümesini kullanır.
#![allow(dead_code)]

pub mod keyed;
pub mod kural;
pub mod tohum;
