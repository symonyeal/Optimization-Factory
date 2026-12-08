import Std

set_option warningAsError true

namespace QuboBound

structure Term where
  coefficient : Int
  /-- `none` means that the partial assignment has yet to determine the product. -/
  fixed : Option Bool
  active : Bool

def Term.Consistent (t : Term) : Prop :=
  ∀ b, t.fixed = some b → t.active = b

def Term.value (t : Term) : Int :=
  if t.active then t.coefficient else 0

def Term.lower (t : Term) : Int :=
  match t.fixed with
  | some true => t.coefficient
  | some false => 0
  | none => min 0 t.coefficient

private theorem term_lower (t : Term) (h : t.Consistent) : t.lower ≤ t.value := by
  rcases t with ⟨c, fixed, active⟩
  cases fixed with
  | none =>
    cases active
    · exact Int.min_le_left 0 c
    · exact Int.min_le_right 0 c
  | some b =>
    have equal : active = b := h b rfl
    subst active
    cases b <;> exact Int.le_refl _

theorem sum_lower (terms : List Term) (h : ∀ t ∈ terms, t.Consistent) :
    (terms.map Term.lower).sum ≤ (terms.map Term.value).sum := by
  induction terms with
  | nil => simp
  | cons t ts ih =>
    have head := term_lower t (h t (by simp))
    have tail := ih (fun s hs => h s (by simp [hs]))
    simp only [List.map_cons, List.sum_cons]
    omega

/-- A completion consistent with the partial term values cannot beat this incumbent. -/
theorem prune_sound (terms : List Term) (offset incumbent : Int)
    (h : ∀ t ∈ terms, t.Consistent) (prune : incumbent ≤ offset + (terms.map Term.lower).sum) :
    incumbent ≤ offset + (terms.map Term.value).sum := by
  have bound := sum_lower terms h
  omega

#print axioms prune_sound

end QuboBound
