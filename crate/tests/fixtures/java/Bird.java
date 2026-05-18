public class Bird extends Animal implements Flyable {
    public Bird(String name) {
        super(name);
    }

    @Override
    public void makeSound() {
        System.out.println("Tweet!");
    }

    @Override
    public void fly() {
        System.out.println("Flap flap!");
    }
}
