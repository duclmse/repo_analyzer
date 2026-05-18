public interface Flyable {
    void fly();

    default boolean canFly() {
        return true;
    }
}
